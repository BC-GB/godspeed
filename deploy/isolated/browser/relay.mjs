import { timingSafeEqual } from "node:crypto";
import { createServer as createHttpServer, request } from "node:http";
import { connect, createServer } from "node:net";

const MAX_AGENT_BODY = 1024 * 1024;

/** Run beside Godspeed in its isolated network namespace. The gateway sees only the socket. */
export function privateRelay(socketPath, port = 3000) {
	return createServer((browserSide) => {
		const serverSide = connect({ host: "127.0.0.1", port });
		browserSide.on("error", () => serverSide.destroy());
		serverSide.on("error", () => browserSide.destroy());
		browserSide.on("close", () => serverSide.destroy());
		serverSide.on("close", () => browserSide.destroy());
		browserSide.pipe(serverSide).pipe(browserSide);
	}).listen(socketPath);
}

export function agentRelay(socketPath, token, port = 3000) {
	if (!/^[a-f0-9]{64}$/.test(token)) throw new Error("Invalid Godspeed agent key.");
	const expected = Buffer.from("Bearer " + token);
	const server = createHttpServer({
		requestTimeout: 30_000, headersTimeout: 10_000, maxHeaderSize: 8192,
	}, (incoming, response) => {
		const reject = (status) => response.writeHead(status, { Connection: "close" }).end();
		if (incoming.method !== "POST" || incoming.url !== "/api/mcp") return reject(404);
		const authorization = Buffer.from(incoming.headers.authorization ?? "");
		if (authorization.length !== expected.length || !timingSafeEqual(authorization, expected)) return reject(401);
		const length = Number(incoming.headers["content-length"]);
		if (incoming.headers["transfer-encoding"] || !Number.isSafeInteger(length) ||
			length < 1 || length > MAX_AGENT_BODY) return reject(413);

		const upstream = request({
			host: "127.0.0.1", port, path: "/api/mcp", method: "POST", agent: false,
			headers: {
				Authorization: incoming.headers.authorization,
				"Content-Type": "application/json", "Content-Length": length,
				Accept: incoming.headers.accept ?? "application/json",
			},
		}, (reply) => {
			for (const name of ["content-type", "content-length"]) {
				if (reply.headers[name] !== undefined) response.setHeader(name, reply.headers[name]);
			}
			response.writeHead(reply.statusCode);
			reply.on("error", () => response.destroy());
			reply.pipe(response);
		});
		upstream.on("error", () => response.headersSent ? response.destroy() : reject(502));
		incoming.on("error", () => upstream.destroy());
		response.on("close", () => upstream.destroy());
		incoming.pipe(upstream);
	});
	server.maxConnections = 32;
	return server.listen(socketPath);
}
