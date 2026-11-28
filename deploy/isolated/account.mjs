import { readFileSync } from "node:fs";
import { createServer, request } from "node:http";
import { startView } from "/broker-code/view.mjs";

const host = process.env.LH_VIEW_HOST;
if (!/^127\.0\.0\.1:\d{4,5}$/.test(host ?? "")) throw new Error("Account setup requires a loopback origin.");
const token = readFileSync("/view-secret/token", "utf8").trim();
const socketPath = "/tmp/account.sock";
process.umask(0o077);
await startView({ token, host, port: socketPath });

// The existing account page uses its bearer capability. Keep its cookie off the
// loopback hostname, where browsers would also send it to other local services.
const pages = new Set(["/account.html", "/account.js", "/style.css"]);
const server = createServer({ requestTimeout: 12_000, maxHeaderSize: 8192 }, (req, res) => {
	if (req.headers.host !== host) return res.writeHead(403).end();
	const route = req.url ?? "";
	const allowed = req.method === "GET"
		? pages.has(route) || route.startsWith("/auth/callback?")
		: req.method === "POST" && route === "/subscription";
	if (!allowed) return res.writeHead(404).end();
	const length = Number(req.headers["content-length"] ?? 0);
	if (req.headers["transfer-encoding"] || !Number.isSafeInteger(length) || length < 0 || length > 65_536) {
		return res.writeHead(413).end();
	}

	const headers = { Host: host };
	for (const name of ["origin", "sec-fetch-site", "content-type", "content-length", "x-view-token"]) {
		if (req.headers[name] !== undefined) headers[name] = req.headers[name];
	}
	const upstream = request({ socketPath, path: route, method: req.method, headers, agent: false }, (reply) => {
		const { "set-cookie": _cookie, ...safeHeaders } = reply.headers;
		res.writeHead(reply.statusCode, safeHeaders);
		reply.on("error", () => res.destroy());
		reply.pipe(res);
	});
	upstream.setTimeout(17_000, () => upstream.destroy());
	upstream.on("error", () => res.headersSent ? res.destroy() : res.writeHead(502).end());
	req.on("error", () => upstream.destroy());
	res.on("close", () => upstream.destroy());
	req.pipe(upstream);
});
server.maxConnections = 32;
server.listen(8080, "0.0.0.0");
