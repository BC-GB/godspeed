import { randomBytes, timingSafeEqual } from "node:crypto";
import { createServer, request } from "node:http";
import { readFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const SESSION_SECONDS = 8 * 60 * 60;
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

export function gateway({ publicOrigin, key, socketPath, now = Date.now }) {
	const origin = new URL(publicOrigin);
	if (origin.origin !== publicOrigin || (origin.protocol !== "https:" && (origin.protocol !== "http:" || origin.hostname !== "127.0.0.1"))) throw new Error("Use an HTTPS origin or a loopback test origin.");
	if (!/^[0-9a-f]{64}$/.test(key) || !socketPath.startsWith("/")) throw new Error("Configure a dedicated 32-byte gateway key and a Unix socket.");
	const sessions = new Map();
	const sessionId = (req) => (req.headers.cookie ?? "").split(/;\s*/).find((part) => part.startsWith("gs_study="))?.slice(9);
	const cookie = (value, seconds) => `gs_study=${value}; Path=/; HttpOnly; SameSite=Strict; Max-Age=${seconds}${origin.protocol === "https:" ? "; Secure" : ""}`;
	const authenticated = (req) => (sessions.get(sessionId(req)) ?? 0) > now();
	return createServer({ requestTimeout: 60_000, headersTimeout: 10_000, maxHeaderSize: 16 * 1024 }, async (req, res) => {
		const reply = (status, text = "") => { res.writeHead(status, { "Content-Type": "text/plain; charset=utf-8" }); res.end(text); };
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
				: '<form method="post" action="/unlock"><label>Access key <input type="password" name="key" required></label> <button>Open</button></form>';
			return res.end(`<!doctype html><html lang="en"><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>Godspeed study access</title><main><h1>Godspeed study access</h1>${controls}</main>`);
		}
		if (req.method === "POST" && path === "/unlock") {
			if (size > 1024 || !req.headers["content-type"]?.startsWith("application/x-www-form-urlencoded")) return reply(400);
			try {
				const form = new URLSearchParams(await readSmall(req, 1024));
				if (!equal(form.get("key") ?? "", Buffer.from(key))) return reply(403);
				for (const [id, expires] of sessions) {
					if (expires <= now()) sessions.delete(id);
				}
				sessions.delete(sessionId(req));
				const id = randomBytes(32).toString("hex");
				sessions.set(id, now() + SESSION_SECONDS * 1000);
				res.writeHead(303, { Location: "/", "Set-Cookie": cookie(id, SESSION_SECONDS) });
				return res.end();
			} catch { return reply(400); }
		}
		if (req.method === "POST" && path === "/lock") {
			sessions.delete(sessionId(req));
			res.writeHead(303, { Location: "/unlock", "Set-Cookie": cookie("", 0) });
			return res.end();
		}
		if (!permitted(req.method, path)) return reply(404);
		if (!authenticated(req)) {
			if (req.method === "GET" && req.headers.accept?.includes("text/html") && !path.startsWith("/api/")) {
				res.writeHead(303, { Location: "/unlock" });
				return res.end();
			}
			return reply(401);
		}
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
		const upstream = request({ socketPath, path: target, method: req.method, headers }, async (response) => {
			if (path === "/api/mcp-access" && req.method === "GET") {
				try {
					const raw = JSON.parse(await readSmall(response, 64 * 1024));
					const safe = Object.fromEntries(statusFields.filter((name) => Object.hasOwn(raw, name)).map((name) => [name, raw[name]]));
					res.writeHead(response.statusCode, { "Content-Type": "application/json" });
					return res.end(JSON.stringify(safe));
				} catch { return reply(502); }
			}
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
		upstream.on("error", () => res.headersSent ? res.destroy() : reply(502));
		res.on("close", () => upstream.destroy());
		req.on("aborted", () => upstream.destroy());
		if (abortBody === undefined) req.pipe(upstream);
		else upstream.end(abortBody);
	});
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	const { GODSPEED_PUBLIC_ORIGIN, GODSPEED_UPSTREAM_SOCKET, GODSPEED_GATEWAY_KEY_FILE, GODSPEED_GATEWAY_PORT } = process.env;
	const key = readFileSync(GODSPEED_GATEWAY_KEY_FILE, "utf8").trim();
	gateway({ publicOrigin: GODSPEED_PUBLIC_ORIGIN, socketPath: GODSPEED_UPSTREAM_SOCKET, key }).listen(Number(GODSPEED_GATEWAY_PORT ?? 3228), "127.0.0.1");
}
