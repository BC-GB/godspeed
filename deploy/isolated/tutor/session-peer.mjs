import { createServer } from "node:net";
import { chmodSync, lstatSync, unlinkSync } from "node:fs";
import { randomUUID } from "node:crypto";
import { completedOutput, post } from "./worker.mjs";

const MAX_LINE = 4 * 1024 * 1024;
const MAX_STATE = 2 * 1024 * 1024;
const MAX_THREADS = 8;
const MAX_STEPS = 32;
const MAX_CONNECTIONS = 2;
const MAX_ACTIVE_TURNS = 3;
const TURN_TIMEOUT_MS = 5 * 60_000;
const TOOL_NAME = /^[A-Za-z0-9_-]{1,64}$/;
const INLINE_IMAGE = /^data:image\/(?:png|jpeg|webp|gif);base64,[A-Za-z0-9+/]+={0,2}$/;

function textParts(input, toolResult) {
	if (!Array.isArray(input)) throw new Error("Missing input");
	return input.map(part => {
		if (part.type === (toolResult ? "inputText" : "text") && typeof part.text === "string") {
			return { type: "input_text", text: part.text };
		}
		const url = toolResult ? part.imageUrl : part.url;
		if (part.type === (toolResult ? "inputImage" : "image") && typeof url === "string" && INLINE_IMAGE.test(url)) {
			return { type: "input_image", image_url: url, detail: "auto" };
		}
		throw new Error("Unsupported input");
	});
}

function add(thread, item, destination = thread.input) {
	const size = Buffer.byteLength(JSON.stringify(item));
	if (thread.bytes + size > MAX_STATE) throw new Error("The session needs to be reopened with a shorter transcript.");
	thread.bytes += size;
	destination.push(item);
}

function nativeTurn(id, status, message) {
	return { id, status, items: [], error: message ? { message } : null };
}

function handle(socket, model, brokerSocket, prepare) {
	const threads = new Map();
	const pending = new Map();
	let initialized = false;
	let serial = 0;
	let line = [];
	let bytes = 0;

	const send = value => {
		if (socket.destroyed) return;
		const data = JSON.stringify(value) + "\n";
		if (Buffer.byteLength(data) > MAX_LINE || socket.writableLength + Buffer.byteLength(data) > MAX_LINE) {
			socket.destroy();
			return;
		}
		socket.write(data);
	};
	const reply = (id, result) => send({ id, result });
	const refuse = (id, message) => send({ id, error: { code: -32602, message } });
	const notify = (method, params) => send({ method, params });
	const active = (thread, turn) => thread.turn === turn && !turn.abort.signal.aborted && !socket.destroyed;

	function finish(thread, turn, status, message) {
		if (thread.turn !== turn) return;
		thread.turn = undefined;
		clearTimeout(turn.timeout);
		turn.abort.abort();
		if (turn.request !== undefined) pending.delete(turn.request);
		if (status !== "completed" && !turn.endsWithTool) threads.delete(thread.id);
		notify("turn/completed", { threadId: thread.id, turn: nativeTurn(turn.id, status, message) });
	}

	async function run(thread, turn) {
		try {
			if (!active(thread, turn)) return;
			if (++turn.steps > MAX_STEPS) throw new Error("The isolated session exceeded its tool step limit.");
			const signal = AbortSignal.any([turn.abort.signal, AbortSignal.timeout(120_000)]);
			thread.input.push(...turn.steers.splice(0));
			const body = await prepare(JSON.stringify({
				model, instructions: thread.instructions, store: false, stream: true,
				input: thread.input, ...(thread.tools.length ? { tools: thread.tools, parallel_tool_calls: false } : {}),
			}), signal);
			if (!active(thread, turn)) return;
			let usage;
			const output = await completedOutput(await post(brokerSocket, body, signal), value => { usage = value; });
			if (!active(thread, turn)) return;
			if (usage) notify("thread/tokenUsage/updated", { threadId: thread.id, turnId: turn.id, tokenUsage: { last: {
				inputTokens: usage.input_tokens, cachedInputTokens: usage.input_tokens_details?.cached_tokens, outputTokens: usage.output_tokens,
			} } });
			const calls = output.filter(item => item.type === "function_call");
			if (calls.length > 1) throw new Error("The broker returned parallel tool calls.");
			for (const item of output) {
				if (item.type === "reasoning") continue;
				if (item.type === "function_call") {
					const name = item.name?.replace(/^learnharness\./, "");
					if (!thread.tools.some(tool => tool.name === name) || (item.namespace && item.namespace !== "learnharness")) {
						throw new Error("The isolated tutor selected an unknown tool.");
					}
					const args = JSON.parse(item.arguments);
					if (!args || typeof args !== "object" || Array.isArray(args) || typeof item.call_id !== "string" || !TOOL_NAME.test(item.call_id)) {
						throw new Error("Invalid tool call");
					}
					const request = ++serial;
					const call = { type: "dynamicToolCall", id: item.call_id, tool: name, arguments: args, namespace: null };
					add(thread, { type: "function_call", call_id: item.call_id, name, arguments: item.arguments });
					turn.request = request;
					pending.set(request, { thread, turn, call });
					send({ id: request, method: "item/tool/call", params: { threadId: thread.id, turnId: turn.id, callId: call.id, tool: name, arguments: args } });
				} else if (item.type === "message") {
					const text = (item.content ?? []).map(part => part.type === "refusal" ? part.refusal : part.type === "output_text" ? part.text : "").join("\n");
					if (!text) continue;
					const id = randomUUID();
					add(thread, { role: "assistant", content: [{ type: "output_text", text }] });
					notify("item/agentMessage/delta", { threadId: thread.id, turnId: turn.id, itemId: id, delta: text });
					notify("item/completed", { threadId: thread.id, turnId: turn.id, item: { type: "agentMessage", id, text } });
				} else throw new Error("Unsupported response item");
			}
			if (!calls.length) {
				if (turn.steers.length) await run(thread, turn);
				else finish(thread, turn, "completed");
			}
		} catch (error) {
			if (active(thread, turn)) {
				const reason = error.message === "Subscription inference is locked by the broker." ? error.message : "The isolated tutor could not complete this request.";
				finish(thread, turn, "failed", reason);
			}
		}
	}

	async function answered(id, result) {
		const work = pending.get(id);
		if (!work) return;
		pending.delete(id);
		const { thread, turn, call } = work;
		turn.request = undefined;
		if (!active(thread, turn)) return;
		try {
			add(thread, { type: "function_call_output", call_id: call.id, output: textParts(result?.contentItems, true) });
			notify("item/completed", { threadId: thread.id, turnId: turn.id, item: { ...call, status: "completed", success: result.success === true } });
			// CodexConnection interrupts once it receives the tool completion.
			turn.endsWithTool = result.godspeedEndsTurn === true;
			if (!turn.endsWithTool) await run(thread, turn);
			else thread.input.push(...turn.steers.splice(0));
		} catch {
			if (active(thread, turn)) finish(thread, turn, "failed", "The isolated tutor could not use the tool result.");
		}
	}

	function receive({ id, method, params = {}, result }) {
		if (typeof method !== "string") {
			if (initialized) void answered(id, result);
			return;
		}
		if (method === "initialize" && !initialized) {
			initialized = true;
			reply(id, { userAgent: "godspeed-isolated", platformFamily: "unix", platformOs: "linux" });
			return;
		}
		if (!initialized) { socket.destroy(); return; }
		if (method === "initialized") return;
		if (method === "model/list") {
			reply(id, { data: [{ id: model, model, displayName: model, description: "", hidden: false, isDefault: true }], nextCursor: null });
			return;
		}
		const thread = threads.get(params.threadId);
		try {
			switch (method) {
			case "thread/start": {
				if (typeof params.developerInstructions !== "string" || !Array.isArray(params.dynamicTools)) throw new Error("Invalid thread settings");
				const tools = params.dynamicTools.map(tool => {
					if (!TOOL_NAME.test(tool.name) || tool.inputSchema?.type !== "object") throw new Error("Invalid tools");
					return { type: "function", name: tool.name, description: tool.description, parameters: tool.inputSchema, strict: false };
				});
				const bytes = Buffer.byteLength(JSON.stringify([params.developerInstructions, tools]));
				if (bytes > MAX_STATE) throw new Error("Thread settings are too large");
				if (threads.size >= MAX_THREADS) {
					const idle = [...threads.values()].find(entry => !entry.turn);
					if (!idle) throw new Error("The isolated tutor is busy");
					threads.delete(idle.id);
				}
				const key = randomUUID();
				threads.set(key, { id: key, instructions: params.developerInstructions, tools, bytes, input: [], ephemeral: params.ephemeral === true });
				reply(id, { thread: { id: key }, model });
				break;
			}
			case "thread/resume":
				if (!thread || thread.turn) throw new Error("Session state is unavailable; reopen from the saved transcript");
				reply(id, { thread: { id: thread.id }, model });
				break;
			case "thread/unsubscribe":
				if (thread?.turn) finish(thread, thread.turn, "interrupted");
				if (thread?.ephemeral) threads.delete(thread.id);
				reply(id, {});
				break;
			case "turn/start": {
				if (!thread || thread.turn) throw new Error("Session unavailable");
				if ([...threads.values()].filter(entry => entry.turn).length >= MAX_ACTIVE_TURNS) throw new Error("The isolated tutor is busy");
				add(thread, { role: "user", content: textParts(params.input, false) });
				const turn = { id: randomUUID(), abort: new AbortController(), steps: 0, steers: [] };
				turn.timeout = setTimeout(() => finish(thread, turn, "failed", "The isolated tutor timed out."), TURN_TIMEOUT_MS);
				thread.turn = turn;
				reply(id, { turn: nativeTurn(turn.id, "inProgress") });
				notify("turn/started", { threadId: thread.id, turn: nativeTurn(turn.id, "inProgress") });
				void run(thread, turn);
				break;
			}
			case "turn/steer":
				if (!thread?.turn || thread.turn.id !== params.expectedTurnId || thread.turn.endsWithTool) throw new Error("Turn unavailable");
				add(thread, { role: "user", content: textParts(params.input, false) }, thread.turn.steers);
				reply(id, { turnId: thread.turn.id });
				break;
			case "turn/interrupt":
				reply(id, {});
				if (thread?.turn?.id === params.turnId) finish(thread, thread.turn, "interrupted");
				break;
			default:
				refuse(id, "Operation unavailable in the isolated session peer");
			}
		} catch (error) {
			refuse(id, error.message);
		}
	}

	socket.on("error", () => socket.destroy());
	socket.on("close", () => {
		for (const thread of threads.values()) {
			if (thread.turn) finish(thread, thread.turn, "interrupted");
		}
	});
	socket.on("data", chunk => {
		let start = 0;
		for (let end; start < chunk.length; start = end < 0 ? chunk.length : end + 1) {
			end = chunk.indexOf(10, start);
			const part = chunk.subarray(start, end < 0 ? chunk.length : end);
			bytes += part.length;
			if (bytes > MAX_LINE) { socket.destroy(); return; }
			line.push(part);
			if (end < 0) continue;
			try { receive(JSON.parse(Buffer.concat(line, bytes))); }
			catch { socket.destroy(); return; }
			line = [];
			bytes = 0;
		}
	});
}

export function listen({ socketPath, brokerSocket, model, prepare }) {
	if (!/^[A-Za-z0-9._-]{1,120}$/.test(model ?? "")) throw new Error("Select an isolated tutor model.");
	let count = 0;
	try {
		if (!lstatSync(socketPath).isSocket()) throw new Error("Unexpected session path.");
		unlinkSync(socketPath);
	} catch (error) {
		if (error.code !== "ENOENT") throw error;
	}
	process.umask(0o177);
	return createServer(socket => {
		if (count >= MAX_CONNECTIONS) { socket.destroy(); return; }
		count++;
		socket.once("close", () => count--);
		handle(socket, model, brokerSocket, prepare);
	}).listen(socketPath, () => chmodSync(socketPath, 0o600));
}
