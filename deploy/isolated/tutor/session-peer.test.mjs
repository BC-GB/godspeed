import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtemp, rm, stat } from "node:fs/promises";
import { createServer } from "node:http";
import { createConnection } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { listen } from "./session-peer.mjs";

const speak = text => ({ type: "message", content: [{ type: "output_text", text }] });
const input = text => [{ type: "text", text }];

test("the session peer records a terminal tool, resumes, and cancels the broker stream", { skip: process.platform === "win32", timeout: 10_000 }, async (t) => {
	const directory = await mkdtemp(join(tmpdir(), "godspeed-session-"));
	const socketPath = join(directory, "session");
	const brokerSocket = join(directory, "broker");
	const requests = [];
	let cancelSeen;
	const started = new Promise(resolve => { cancelSeen = resolve; });
	let cancelDone;
	const cancelled = new Promise(resolve => { cancelDone = resolve; });
	const broker = createServer(async (req, res) => {
		assert.equal(req.url, "/v1/responses");
		const parts = [];
		for await (const part of req) parts.push(part);
		const body = JSON.parse(Buffer.concat(parts));
		requests.push(body);
		const user = body.input.findLast(item => item.role === "user").content[0].text;
		if (user === "cancel") {
			res.on("close", cancelDone);
			res.writeHead(200, { "content-type": "text/event-stream" });
			res.flushHeaders();
			cancelSeen();
			return;
		}
		if (user === "locked") {
			res.writeHead(423).end();
			return;
		}
		const output = user === "teach"
			? [speak("A lesson."), { type: "function_call", name: "quiz", call_id: "call_1", arguments: '{"question":"Why?"}' }]
			: [speak("That is correct.")];
		res.writeHead(200, { "content-type": "text/event-stream" });
		res.end("data: " + JSON.stringify({ type: "response.completed", response: { status: "completed", output } }) + "\n\n");
	}).listen(brokerSocket);
	await once(broker, "listening");
	const peer = listen({ socketPath, brokerSocket, model: "synthetic-model", prepare: async body => Buffer.from(body) });
	await once(peer, "listening");
	const socket = createConnection(socketPath);
	const reader = createInterface({ input: socket })[Symbol.asyncIterator]();
	t.after(async () => {
		socket.destroy();
		await Promise.all([new Promise(resolve => peer.close(resolve)), new Promise(resolve => broker.close(resolve))]);
		await rm(directory, { recursive: true, force: true });
	});
	assert.equal((await stat(socketPath)).mode & 0o777, 0o600);
	let serial = 0;
	const send = message => socket.write(JSON.stringify(message) + "\n");
	const read = async () => JSON.parse((await reader.next()).value);
	const rpc = async (method, params = {}) => {
		const id = "r" + ++serial;
		send({ id, method, params });
		const reply = await read();
		assert.equal(reply.id, id);
		return reply;
	};
	await rpc("initialize");
	const { result: { thread } } = await rpc("thread/start", {
		developerInstructions: "Teach.", dynamicTools: [{ name: "quiz", description: "Ask", inputSchema: { type: "object" } }],
	});
	const threadId = thread.id;
	const sendTurn = async text => {
		const reply = await rpc("turn/start", { threadId, input: input(text), model: "ignored-client-selection" });
		assert.equal((await read()).method, "turn/started");
		return reply.result.turn.id;
	};
	const turnId = await sendTurn("teach");
	assert.equal((await read()).params.delta, "A lesson.");
	assert.equal((await read()).params.item.text, "A lesson.");
	const call = await read();
	assert.equal(call.method, "item/tool/call");
	send({ id: call.id, result: { contentItems: [{ type: "inputText", text: "Question recorded." }], success: true, godspeedEndsTurn: true } });
	assert.equal((await read()).params.item.tool, "quiz");
	assert.ok((await rpc("turn/interrupt", { threadId, turnId })).result);
	assert.equal((await read()).params.turn.status, "interrupted");
	assert.equal(requests.length, 1);
	await rpc("thread/unsubscribe", { threadId });
	assert.equal((await rpc("thread/resume", { threadId })).result.thread.id, threadId);
	await sendTurn("answer");
	assert.equal((await read()).params.delta, "That is correct.");
	await read();
	assert.equal((await read()).params.turn.status, "completed");
	assert.equal(requests[1].model, "synthetic-model");
	assert.deepEqual(requests[1].input.map(item => item.type ?? item.role), ["user", "assistant", "function_call", "function_call_output", "user"]);
	const stopId = await sendTurn("cancel");
	await started;
	await rpc("turn/interrupt", { threadId, turnId: stopId });
	assert.equal((await read()).params.turn.status, "interrupted");
	await cancelled;
	assert.match((await rpc("thread/resume", { threadId })).error.message, /saved transcript/);
	const newThread = (await rpc("thread/start", { developerInstructions: "Teach.", dynamicTools: [] })).result.thread.id;
	await rpc("turn/start", { threadId: newThread, input: input("locked") });
	await read();
	assert.match((await read()).params.turn.error.message, /locked by the broker/);
});
