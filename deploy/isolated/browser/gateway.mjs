import { randomBytes, timingSafeEqual } from "node:crypto";
import { createServer, request } from "node:http";
import { renameSync, rmSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const SESSION_SECONDS = 8 * 60 * 60;
const MAX_ACTIVE_REQUESTS = 32;
const MAX_CONNECTIONS = 64;
const MAX_UPLOAD = 64 * 1024 * 1024;
const statusFields = ["agentConnected", "agentTeaching", "agentName", "helperHere", "helperCovering", "pendingWork", "pendingTurns", "helperWork", "claimedLessons", "terminals", "outsideHere"];
const responseHeaders = ["content-type", "content-disposition", "content-encoding", "content-range", "accept-ranges", "etag", "last-modified"];
const requestHeaders = ["accept", "content-type", "content-length", "range", "if-none-match", "if-modified-since", "last-event-id"];
const readApi = [
	/^\/api\/(boot|chats|deadlines|events|graph|jobs|mcp-access|progress|reading|settings|spaces|vault)$/,
	/^\/api\/chats\/[\w-]+(?:\/(documents|markdown|problems|stream|vault-notes))?$/,
	/^\/api\/(cited|deadline|deadlines|spaces)\/[\w-]+$/,
	/^\/api\/cited\/[\w-]+\/page\/\d+$/,
	/^\/api\/spaces\/[\w-]+\/deadlines(?:\/[\w-]+\/about)?$/,
	/^\/api\/spaces\/[\w-]+\/vault-notes$/,
];
const postApi = [
	/^\/api\/(chat|chats|spaces)$/,
	/^\/api\/activity\/abort$/,
	/^\/api\/chats\/[\w-]+\/(dismiss|keep-going|kept|review|steer|vault-words)$/,
	/^\/api\/spaces\/[\w-]+\/files$/,
];

function permitted(method, path) {
	if (method === "POST") return postApi.some((rule) => rule.test(path));
	if (method === "PUT") return /^\/api\/spaces\/[\w-]+\/files\/[\w-]+$/.test(path);
	if (method !== "GET" && method !== "HEAD") return false;
	return path.startsWith("/api") ? readApi.some((rule) => rule.test(path)) : !path.startsWith("/plugin-");
}

function equal(left, right) {
	const buffer = Buffer.from(left);
	return buffer.length === right.length && timingSafeEqual(buffer, right);
}

async function readSmall(stream, limit) {
	let size = 0;
	const chunks = [];
	for await (const chunk of stream) {
		size += chunk.length;
		if (size > limit) throw new Error("Body too large");
		chunks.push(chunk);
	}
	return Buffer.concat(chunks).toString("utf8");
}

export function gateway({ publicOrigin, keyFile, socketPath, now = Date.now }) {
	const origin = new URL(publicOrigin);
	const loopback = origin.hostname === "godspeed.localhost" || origin.hostname === "127.0.0.1";
	if (origin.origin !== publicOrigin || (origin.protocol !== "https:" && (origin.protocol !== "http:" || !loopback))) throw new Error("Use an HTTPS origin or a loopback origin.");
	if (!keyFile?.startsWith("/") || !socketPath.startsWith("/")) throw new Error("Configure a private access key file and a Unix socket.");
	let expected;
	let expiresAt;
	let generation = 0;
	let rotation;
	let activeBytes = 0;
	const active = new Set();
	function close(entry) {
		entry.upstream?.destroy();
		entry.response?.destroy();
		entry.req.destroy();
		entry.res.destroy();
	}
	function rotateKey() {
		generation++;
		for (const entry of active) close(entry);
		const key = randomBytes(32).toString("hex");
		const staged = keyFile + ".tmp-" + randomBytes(8).toString("hex");
		try {
			writeFileSync(staged, key, { flag: "wx", mode: 0o600 });
			renameSync(staged, keyFile);
		} finally {
			rmSync(staged, { force: true });
		}
		expected = Buffer.from("Basic " + Buffer.from("godspeed:" + key).toString("base64"));
		const lifetime = SESSION_SECONDS * 1000;
		expiresAt = now() + lifetime;
		clearTimeout(rotation);
		rotation = setTimeout(rotateKey, lifetime).unref();
	}
	rotateKey();
	const authenticated = (req) => now() < expiresAt && equal(req.headers.authorization ?? "", expected);
	const server = createServer({ requestTimeout: 60_000, headersTimeout: 10_000, maxHeaderSize: 16 * 1024 }, async (req, res) => {
		const reply = (status, text = "") => {
			if (res.destroyed || res.writableEnded) return;
			res.writeHead(status, { "Content-Type": "text/plain; charset=utf-8" });
			res.end(text);
		};
		res.setHeader("Cache-Control", "no-store");
		res.setHeader("X-Content-Type-Options", "nosniff");
		res.setHeader("Referrer-Policy", "no-referrer");
		res.setHeader("Permissions-Policy", "camera=(), microphone=(), geolocation=()");
		res.setHeader("Content-Security-Policy", "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; worker-src 'self' blob:; frame-src 'self' blob: data:; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'; form-action 'self'; object-src 'none'");
		if (req.headers.host !== origin.host || (req.headers.origin && req.headers.origin !== origin.origin)) return reply(403);
		if (req.headers["sec-fetch-site"] && !["same-origin", "none"].includes(req.headers["sec-fetch-site"])) return reply(403);
		if (!["GET", "HEAD"].includes(req.method) && req.headers.origin !== origin.origin) return reply(403);
		const target = req.url ?? "";
		const path = target.split("?", 1)[0];
		if (!/^\/(?!\/)[a-zA-Z0-9_.\/@+,-]*$/.test(path) || path.split("/").some((segment) => segment === "." || segment === "..")) return reply(400);
		const size = Number(req.headers["content-length"] ?? "0");
		if (req.headers["transfer-encoding"] || !Number.isSafeInteger(size) || size < 0 || size > MAX_UPLOAD) return reply(413);
		if (req.method === "GET" && path === "/unlock") {
			res.writeHead(200, { "Content-Type": "text/html; charset=utf-8" });
			const controls = authenticated(req)
				? '<a href="/">Continue studying</a><form method="post" action="/lock"><button>Sign out</button></form>'
				: '<a href="/">Unlock Study</a>';
			return res.end(`<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Godspeed study access</title><main><h1>Godspeed study access</h1>${controls}</main>`);
		}
		if (req.method === "POST" && path === "/lock") {
			if (!authenticated(req)) return reply(403);
			rotateKey();
			res.writeHead(303, { Location: "/unlock" });
			return res.end();
		}
		if (!permitted(req.method, path)) return reply(404);
		if (!authenticated(req)) {
			res.setHeader("WWW-Authenticate", 'Basic realm="Godspeed Study"');
			return reply(401, "Use the private Godspeed Study access key.");
		}
		if (active.size >= MAX_ACTIVE_REQUESTS || size > MAX_UPLOAD - activeBytes) return reply(503, "Study is busy. Try again.");
		const session = generation;
		const current = () => session === generation && now() < expiresAt;
		const entry = { req, res, upstream: undefined, response: undefined };
		active.add(entry);
		activeBytes += size;
		const finished = () => {
			if (active.delete(entry)) activeBytes -= size;
		};
		res.once("finish", finished);
		res.once("close", finished);
		const headers = Object.fromEntries(requestHeaders.filter((name) => req.headers[name] !== undefined).map((name) => [name, req.headers[name]]));
		headers.host = "127.0.0.1:3000";
		let abortBody;
		if (path === "/api/activity/abort" && req.method === "POST") {
			if (size > 1024 || !req.headers["content-type"]?.startsWith("application/json")) return reply(400);
			try {
				const value = JSON.parse(await readSmall(req, 1024));
				if (value?.kind !== "turn" || typeof value.id !== "string" || !/^chat_[A-Za-z0-9_-]+$/.test(value.id)) return reply(403);
				abortBody = JSON.stringify({ kind: "turn", id: value.id });
				headers["content-type"] = "application/json";
				headers["content-length"] = Buffer.byteLength(abortBody);
			} catch { return reply(400); }
		}
		if (!current() || res.destroyed) return close(entry);
		const upstream = request({ socketPath, path: target, method: req.method, headers }, async (response) => {
			entry.response = response;
			if (!current() || res.destroyed) return close(entry);
			if (path === "/api/mcp-access" && req.method === "GET") {
				try {
					const raw = JSON.parse(await readSmall(response, 64 * 1024));
					if (!current() || res.destroyed) return close(entry);
					const safe = Object.fromEntries(statusFields.filter((name) => Object.hasOwn(raw, name)).map((name) => [name, raw[name]]));
					res.writeHead(response.statusCode, { "Content-Type": "application/json" });
					return res.end(JSON.stringify(safe));
				} catch { return reply(502); }
			}
			if (!current() || res.destroyed) return close(entry);
			for (const name of responseHeaders) {
				if (response.headers[name] !== undefined) res.setHeader(name, response.headers[name]);
			}
			if (response.headers["content-type"]?.startsWith("image/svg+xml")) {
				res.setHeader("Content-Security-Policy", "sandbox; default-src 'none'; style-src 'unsafe-inline'");
			}
			res.writeHead(response.statusCode);
			response.on("error", () => res.destroy());
			response.pipe(res);
		});
		entry.upstream = upstream;
		upstream.on("error", () => {
			if (res.destroyed || res.writableEnded) return;
			if (res.headersSent) res.destroy();
			else reply(502);
		});
		res.on("close", () => upstream.destroy());
		req.on("aborted", () => upstream.destroy());
		if (abortBody === undefined) req.pipe(upstream);
		else upstream.end(abortBody);
	});
	server.maxConnections = MAX_CONNECTIONS;
	server.on("close", () => clearTimeout(rotation));
	return server;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	const { GODSPEED_PUBLIC_ORIGIN, GODSPEED_UPSTREAM_SOCKET, GODSPEED_GATEWAY_KEY_FILE, GODSPEED_GATEWAY_PORT } = process.env;
	gateway({ publicOrigin: GODSPEED_PUBLIC_ORIGIN, socketPath: GODSPEED_UPSTREAM_SOCKET, keyFile: GODSPEED_GATEWAY_KEY_FILE }).listen(Number(GODSPEED_GATEWAY_PORT ?? 3228), "127.0.0.1");
}
