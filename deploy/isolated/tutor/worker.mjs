import { request } from "node:http";

const MAX_REQUEST = 1024 * 1024;
const MAX_RESPONSE = 16 * MAX_REQUEST;
export function post(socketPath, body, signal) {
	if (body.length > MAX_REQUEST) throw new Error("The tutor request exceeded the broker limit.");
	return new Promise((resolve, reject) => {
		const outgoing = request({
			socketPath, path: "/v1/responses", method: "POST", signal,
			headers: { "Content-Type": "application/json", "Content-Length": body.length },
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

export async function completedOutput(response, onUsage) {
	if (response.statusCode !== 200 || !/^text\/event-stream(?:;|$)/i.test(response.headers["content-type"] ?? "")) {
		response.destroy();
		if ([401, 403, 423].includes(response.statusCode)) throw new Error("Subscription inference is locked by the broker.");
		if (response.statusCode === 413) throw new Error("The tutor request exceeded the broker limit.");
		throw new Error("The broker refused the tutor request.");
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
				onUsage(event.response.usage);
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
