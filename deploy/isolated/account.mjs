import { randomBytes, timingSafeEqual } from "node:crypto";
import { lstatSync, unlinkSync, writeFileSync } from "node:fs";
import { createServer, request } from "node:http";
import { socketJson, startView } from "/broker-code/view.mjs";
import { teacherAccount } from "./teacher-account.mjs";

const host = process.env.LH_VIEW_HOST;
if (!/^127\.0\.0\.1:\d{4,5}$/.test(host ?? "")) throw new Error("Account setup requires a loopback origin.");
const token = randomBytes(32).toString("hex");
const accessKey = randomBytes(32).toString("hex");
const authorization = Buffer.from("Basic " + Buffer.from("godspeed:" + accessKey).toString("base64"));
const origin = "http://" + host;
const socketPath = "/tmp/account.sock";
const localStudy = process.env.GODSPEED_LOCAL_ACCESS === "1";
const studyOrigin = process.env.GODSPEED_PUBLIC_ORIGIN;
if (localStudy && (host !== "127.0.0.1:3229" || studyOrigin !== "http://godspeed.localhost:3228")) {
	throw new Error("Teacher sign-in requires the local Study and account origins.");
}
const teacherPage = studyOrigin + "/settings?section=teacher";
process.umask(0o077);
writeFileSync("/tmp/account-access-key", accessKey, { mode: 0o600, flag: "wx" });
await startView({ token, host, port: socketPath });

if (localStudy) {
	const teacherSocket = "/teacher/account.sock";
	const stale = lstatSync(teacherSocket, { throwIfNoEntry: false });
	if (stale) {
		if (!stale.isSocket()) throw new Error("Invalid Teacher account socket.");
		unlinkSync(teacherSocket);
	}
	const teacher = teacherAccount({
		subscription: (operation) => socketJson("/control/admin.sock", "/subscription", "POST", operation),
		redirectUri: origin + "/auth/callback",
		tutorConfigured: Boolean(process.env.GODSPEED_TEACHER_MODEL),
	});
	await new Promise((resolve, reject) => teacher.once("error", reject).listen(teacherSocket, resolve));
}

// Keep the broker view's bearer inside this process. The browser unlock is scoped
// to the account origin and expires when this account service stops.
const pages = new Set(["/account.html", "/account.js", "/style.css"]);
const server = createServer({ requestTimeout: 12_000, maxHeaderSize: 8192 }, (req, res) => {
	if (req.headers.host !== host) return res.writeHead(403).end();
	const route = req.url ?? "";
	if (localStudy && req.method === "GET" && (route === "/" || route === "/account.html")) {
		return res.writeHead(303, { Location: teacherPage, "Cache-Control": "no-store" }).end();
	}
	const callback = req.method === "GET" && route.startsWith("/auth/callback?");
	const allowed = req.method === "GET"
		? pages.has(route) || callback
		: req.method === "POST" && route === "/subscription";
	if (!allowed) return res.writeHead(404).end();
	if (!callback) {
		if (req.headers["sec-fetch-site"] === "cross-site" ||
			(req.method === "POST" && req.headers.origin !== origin)) return res.writeHead(403).end();
		const supplied = Buffer.from(req.headers.authorization ?? "");
		if (supplied.length !== authorization.length || !timingSafeEqual(supplied, authorization)) {
			if (req.method !== "GET") return res.writeHead(403).end();
			return res.writeHead(401, {
				"WWW-Authenticate": 'Basic realm="Godspeed account setup"',
				"Cache-Control": "no-store",
			}).end("Use the Godspeed account access key.");
		}
	}
	const length = Number(req.headers["content-length"] ?? 0);
	if (req.headers["transfer-encoding"] || !Number.isSafeInteger(length) || length < 0 || length > 65_536) {
		return res.writeHead(413).end();
	}

	const headers = { Host: host };
	if (req.method === "POST") headers["x-view-token"] = token;
	for (const name of ["origin", "sec-fetch-site", "content-type", "content-length"]) {
		if (req.headers[name] !== undefined) headers[name] = req.headers[name];
	}
	const upstream = request({ socketPath, path: route, method: req.method, headers, agent: false }, (reply) => {
		reply.on("error", () => res.destroy());
		if (localStudy && callback) {
			reply.resume();
			res.setHeader("Referrer-Policy", "no-referrer");
			res.setHeader("Cache-Control", "no-store");
			if (reply.statusCode === 200) return res.writeHead(303, { Location: teacherPage }).end();
			res.setHeader("Content-Security-Policy", "default-src 'none'; frame-ancestors 'none'; base-uri 'none'");
			return res.writeHead(reply.statusCode, { "Content-Type": "text/html; charset=utf-8" }).end(
				`<!doctype html><title>ChatGPT sign-in</title><p>ChatGPT sign-in didn't finish.</p><a href="${teacherPage}">Back to Teacher settings</a>`,
			);
		}
		const { "set-cookie": _cookie, ...safeHeaders } = reply.headers;
		res.writeHead(reply.statusCode, safeHeaders);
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
