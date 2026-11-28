import { request } from "node:http";
import { posix } from "node:path";
import { setInterval, setTimeout as pause } from "node:timers/promises";

const MAX_REQUEST = 1024 * 1024;
const MAX_RESPONSE = 16 * MAX_REQUEST;
const MODEL_NAME = /^[A-Za-z0-9._-]{1,120}$/;
const TOOL_NAME = /^[A-Za-z0-9_-]{1,64}$/;
const IMAGE_TYPE = /^image\/(?:png|jpeg|webp|gif)$/;
const SOCKET_DISCONNECT = new Set(["ECONNREFUSED", "ECONNRESET", "ENOENT", "EPIPE"]);

class WorkFailure extends Error {
	constructor(reason) {
		super(reason);
		this.reason = reason;
	}
}

function post(socketPath, path, value, headers, signal) {
	const body = Buffer.isBuffer(value) ? value : Buffer.from(JSON.stringify(value), "utf8");
	if (body.length > MAX_REQUEST) throw new WorkFailure("context_limit");
	return new Promise((resolve, reject) => {
		const outgoing = request({
			socketPath, path, method: "POST", signal,
			headers: { "Content-Type": "application/json", "Content-Length": body.length, ...headers },
		}, resolve);
		outgoing.on("error", reject);
		outgoing.end(body);
	});
}

async function* boundedText(response) {
	const decoder = new TextDecoder("utf-8", { fatal: true });
	let bytes = 0;
	for await (const chunk of response) {
		bytes += chunk.length;
		if (bytes > MAX_RESPONSE) throw new Error("The tutor response exceeded the message limit.");
		yield decoder.decode(chunk, { stream: true });
	}
	yield decoder.decode();
}

async function jsonBody(response) {
	let text = "";
	for await (const chunk of boundedText(response)) text += chunk;
	return JSON.parse(text);
}

async function completedOutput(response) {
	if (response.statusCode !== 200 || !/^text\/event-stream(?:;|$)/i.test(response.headers["content-type"] ?? "")) {
		response.destroy();
		if ([401, 403, 423].includes(response.statusCode)) throw new WorkFailure("subscription");
		if (response.statusCode === 413) throw new WorkFailure("context_limit");
		throw new WorkFailure("provider");
	}
	let pending = "";
	let data = [];
	let output;
	const consume = (line) => {
		if (line.startsWith("data:")) {
			data.push(line.slice(5).replace(/^ /, ""));
		} else if (!line && data.length) {
			const raw = data.join("\n");
			data = [];
			if (raw === "[DONE]") return;
			const event = JSON.parse(raw);
			if (["response.incomplete", "response.failed", "error"].includes(event.type) || event.response?.error) {
				throw new Error("The provider reported an incomplete tutor response.");
			}
			if (event.type === "response.completed") {
				if (output || event.response?.status !== "completed" || !Array.isArray(event.response.output)) {
					throw new Error("The provider returned an invalid terminal tutor response.");
				}
				output = event.response.output;
			}
		}
	};
	for await (const chunk of boundedText(response)) {
		pending += chunk;
		const lines = pending.split("\n");
		pending = lines.pop();
		for (const line of lines) consume(line.replace(/\r$/, ""));
	}
	if (!output || data.length || pending.trim()) throw new Error("The tutor stream ended without a complete response.");
	return output;
}

function workPayload(model, work, refusal) {
	if (work.version !== 1 || typeof work.instructions !== "string" || !Array.isArray(work.messages) ||
		!Array.isArray(work.tools) || !Array.isArray(work.images)) {
		throw new Error("Godspeed returned an unsupported work item.");
	}
	const names = new Set();
	const tools = work.tools.map(({ name, description, parameters }) => {
		if (typeof name !== "string" || !TOOL_NAME.test(name) || names.has(name) || typeof description !== "string" || parameters?.type !== "object") {
			throw new Error("Godspeed returned an invalid native tool declaration.");
		}
		names.add(name);
		return { type: "function", name, description, parameters, strict: false };
	});
	const content = [{
		type: "input_text",
		text: JSON.stringify({
			lesson: work.lessonTitle, kind: work.kind, task: work.task,
			messages: work.messages, ...(refusal === undefined ? {} : { responseRefused: refusal }),
		}),
	}];
	work.images.forEach(({ mimeType, data }, index) => {
		if (!IMAGE_TYPE.test(mimeType) || typeof data !== "string" || !/^[A-Za-z0-9+/]+={0,2}$/.test(data)) {
			throw new WorkFailure("attachment");
		}
		content.push({ type: "input_text", text: "[image " + (index + 1) + "] from the transcript" });
		content.push({ type: "input_image", image_url: "data:" + mimeType + ";base64," + data, detail: "auto" });
	});
	return {
		body: {
			model, instructions: work.instructions, stream: true, store: false,
			input: [{ role: "user", content }],
			...(tools.length ? { tools, parallel_tool_calls: false } : {}),
		},
		names,
	};
}

function answerFrom(output, names) {
	const text = [];
	const calls = [];
	for (const item of output) {
		if (item.type === "reasoning") continue;
		if (item.type === "message") {
			for (const part of item.content ?? []) {
				const value = part.type === "output_text" ? part.text : part.type === "refusal" ? part.refusal : undefined;
				if (typeof value === "string") text.push(value);
			}
		} else if (item.type === "function_call") {
			const name = typeof item.name === "string" ? item.name.replace(/^learnharness\./, "") : "";
			if (!names.has(name) || (item.namespace && item.namespace !== "learnharness")) {
				throw new Error("The tutor selected a tool outside the native work item.");
			}
			const args = JSON.parse(item.arguments);
			if (!args || typeof args !== "object" || Array.isArray(args)) throw new Error("The tutor returned invalid tool arguments.");
			calls.push({ name, arguments: args });
		} else {
			throw new Error("The tutor returned an unsupported kind of action.");
		}
	}
	const reply = text.join("\n").trim();
	if (!reply && !calls.length) throw new Error("The tutor returned an empty reply.");
	return { ...(reply ? { text: reply } : {}), ...(calls.length ? { tool_calls: calls } : {}) };
}

async function brokerAnswer(socket, body, names, prepareRequest, signal) {
	let prepared;
	try {
		prepared = prepareRequest ? await prepareRequest(JSON.stringify(body), signal) : body;
	} catch (error) {
		signal.throwIfAborted();
		if (error?.status === 400) throw new WorkFailure("attachment");
		if (error?.status === 413) throw new WorkFailure("context_limit");
		throw new WorkFailure("provider");
	}
	signal.throwIfAborted();
	try {
		const output = await completedOutput(await post(socket, "/v1/responses", prepared, {}, signal));
		return answerFrom(output, names);
	} catch (error) {
		signal.throwIfAborted();
		if (error instanceof WorkFailure) throw error;
		throw new WorkFailure("provider");
	}
}

export function worker({ workSocket, brokerSocket, token, model, helper = false, prepareRequest }) {
	if (typeof workSocket !== "string" || typeof brokerSocket !== "string" ||
		!posix.isAbsolute(workSocket) || !posix.isAbsolute(brokerSocket) || workSocket === brokerSocket ||
		typeof model !== "string" || !MODEL_NAME.test(model) || typeof token !== "string" || !/^[a-f0-9]{64}$/.test(token)) {
		throw new Error("Configure separate Godspeed and broker sockets, a Godspeed token and a selected model.");
	}
	let id = 0;
	async function call(name, args, signal) {
		const response = await post(workSocket, "/api/mcp", {
			jsonrpc: "2.0", id: ++id, method: "tools/call",
			params: { name, arguments: args, _meta: { "godspeed/agent": helper ? "plan-broker-helper" : "plan-broker-teacher" } },
		}, { Host: "127.0.0.1:3000", Authorization: "Bearer " + token, Accept: "application/json, text/event-stream" }, signal);
		if (response.statusCode !== 200) {
			response.destroy();
			throw new Error("Godspeed refused the tutor connection (HTTP " + response.statusCode + ").");
		}
		const body = await jsonBody(response);
		const result = body.result;
		const text = result?.content?.[0]?.text;
		if (typeof text !== "string" || (!result.isError && !text.startsWith("{"))) throw new Error("Godspeed returned an invalid tutor reply.");
		if (result.isError) {
			if (name === "respond") return { status: "refused", reason: text };
			throw new Error("Godspeed could not deliver the requested tutor work.");
		}
		return JSON.parse(text);
	}

	async function whileActive(workId, body, names, signal) {
		const stop = new AbortController();
		const activeSignal = signal ? AbortSignal.any([signal, stop.signal]) : stop.signal;
		let cancelled = false;
		let monitorFailure;
		const check = async () => {
			const status = await call("read_work", { work_id: workId, status_only: true }, AbortSignal.any([activeSignal, AbortSignal.timeout(5000)]));
			if (status.active === false) { cancelled = true; stop.abort(); }
			else if (status.active !== true) throw new Error("Godspeed could not confirm that the tutor work is active.");
		};
		await check();
		if (cancelled) return null;
		const monitor = (async () => {
			try {
				for await (const _ of setInterval(1000, undefined, { signal: activeSignal, ref: false })) await check();
			} catch (error) {
				if (!activeSignal.aborted) { monitorFailure = error; stop.abort(); }
			}
		})();
		try {
			const reply = await brokerAnswer(brokerSocket, body, names, prepareRequest, activeSignal);
			await check();
			return cancelled ? null : reply;
		} catch (error) {
			if (monitorFailure) throw monitorFailure;
			if (cancelled) return null;
			throw error;
		} finally {
			stop.abort();
			await monitor;
		}
	}

	return async function serveTurn(signal) {
		let job;
		try {
			job = await call("wait_for_work", { timeout_seconds: 25, ...(helper ? { helper: true } : {}) }, signal);
		} catch (error) {
			// An idle wait has sent nothing to the provider, so disconnects can be retried.
			if (signal?.aborted || !SOCKET_DISCONNECT.has(error.code)) throw error;
			await pause(1000, undefined, { signal });
			return false;
		}
		if (job.status === "idle") return false;
		while (job.status === "work" && typeof job.workId === "string") {
			const work = await call("read_work", { work_id: job.workId, structured: true }, signal);
			if (work.workId !== job.workId) throw new Error("Godspeed changed the claimed work item.");
			const answer = async (refusal) => {
				try {
					const { body, names } = workPayload(model, work, refusal);
					const reply = await whileActive(work.workId, body, names, signal);
					if (!reply) return { status: "cancelled" };
					return await call("respond", { work_id: work.workId, ...reply, wait_seconds: 5 }, signal);
				} catch (error) {
					if (!(error instanceof WorkFailure)) throw error;
					const settled = await call("respond", { work_id: work.workId, failed: error.reason }, signal);
					if (settled.status !== "work_failed" && settled.status !== "cancelled") {
						throw new Error("Godspeed did not settle the failed tutor request.");
					}
					return settled;
				}
			};
			job = await answer();
			if (job.status === "refused") job = await answer(job.reason);
		}
		if (job.status === "cancelled" || job.status === "work_failed") return false;
		if (job.status !== "turn_complete") throw new Error("Godspeed did not accept the tutor reply.");
		return true;
	};
}
