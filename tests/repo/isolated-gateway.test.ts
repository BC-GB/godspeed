import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtemp, readFile, rmdir, unlink } from "node:fs/promises";
import { createServer, request, type IncomingHttpHeaders, type OutgoingHttpHeaders, type Server } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import { gateway } from "../../deploy/isolated/browser/gateway.mjs";
import { teacherAccount } from "../../deploy/isolated/teacher-account.mjs";

const loopbackOrigin = "http://godspeed.localhost:3228";
const sharedOrigin = "https://study.example.test";
const tailnetOrigin = "https://study.private-example.ts.net";
const tailnetLogin = "learner@example.test";
const tailnetHost = new URL(tailnetOrigin).host;
const serveHeaders = { host: tailnetHost, "x-forwarded-host": tailnetHost, "x-forwarded-proto": "https", "tailscale-user-login": tailnetLogin };
const socketTest = { skip: process.platform === "win32", timeout: 5_000 };

async function fixture(t: TestContext, origin: string, localAccess: boolean, account?: Server, tailnet?: { tailnetOrigin: string; tailnetLogin: string }) {
	const directory = await mkdtemp(join(tmpdir(), "godspeed-gateway-"));
	const socketPath = join(directory, "study.sock");
	const keyFile = join(directory, "key");
	const teacherSocket = join(directory, "teacher.sock");
	const upstream = createServer((req, res) => res.end(req.url)).listen(socketPath);
	const view = gateway({ publicOrigin: origin, keyFile, socketPath, teacherSocket, localAccess, ...tailnet }).listen(0, "127.0.0.1");
	const close = (server: Server) => new Promise<void>(resolve => server.close(() => resolve()));
	t.after(async () => {
		await Promise.all([close(view), close(upstream), account && close(account)]);
		if (!localAccess) await unlink(keyFile);
		await rmdir(directory);
	});
	await Promise.all([once(upstream, "listening"), once(view, "listening"), account && once(account.listen(teacherSocket), "listening")]);
	const address = view.address();
	assert.ok(address && typeof address !== "string");
	const { port } = address;
	const host = new URL(origin).host;
	function call(path: string, headers: OutgoingHttpHeaders = {}, method = "GET", body?: string) {
		return new Promise<{ status: number | undefined; headers: IncomingHttpHeaders; body: string }>((resolve, reject) => {
			const payloadHeaders = body === undefined ? {} : { "content-type": "application/json", "content-length": Buffer.byteLength(body) };
			const req = request({ hostname: "127.0.0.1", port, path, method, headers: { host, ...payloadHeaders, ...headers }, agent: false }, res => {
				let body = "";
				res.setEncoding("utf8");
				res.on("data", (chunk: string) => { body += chunk; });
				res.on("end", () => resolve({ status: res.statusCode, headers: res.headers, body }));
				res.on("error", reject);
			});
			req.on("error", reject).end(body);
		});
	}
	return { call, keyFile };
}

test("local Study opens directly and keeps the browser request restrictions", socketTest, async t => {
	const { call, keyFile } = await fixture(t, loopbackOrigin, true);
	assert.equal((await call("/api/spaces")).body, "/api/spaces");
	assert.equal((await call("/api/spaces", { origin: loopbackOrigin, "content-length": 0 }, "POST")).status, 200);
	assert.equal((await call("/api/spaces", { origin: sharedOrigin })).status, 403);
	assert.equal((await call("/api/spaces", { "sec-fetch-site": "cross-site" })).status, 403);
	assert.equal((await call("/api/spaces", { "x-forwarded-for": "192.0.2.1" })).status, 403);
	assert.equal((await call("/api/spaces", { host: "study.example.test" })).status, 403);
	assert.equal((await call("/api/settings/providers")).status, 404);
	assert.equal((await call("/lock", { origin: loopbackOrigin, "content-length": 0 }, "POST")).status, 404);
	const oldBookmark = await call("/unlock");
	assert.equal(oldBookmark.status, 303);
	assert.equal(oldBookmark.headers.location, "/");
	await assert.rejects(readFile(keyFile), { code: "ENOENT" });
});

test("local Study can read Teaching instructions through the gateway", socketTest, async t => {
	const { call } = await fixture(t, loopbackOrigin, true);
	const instructions = "/api/settings/prompts";
	assert.equal((await call(instructions)).body, instructions);
	assert.equal((await call(instructions, { "sec-fetch-site": "cross-site" })).status, 403);
	assert.equal((await call(instructions, { origin: loopbackOrigin }, "POST", "{}")).status, 404);
	assert.equal((await call(instructions + "/voice", { origin: loopbackOrigin }, "PUT", "{}")).status, 404);
});

test("local Study forwards its Settings controls to the server", socketTest, async t => {
	const { call } = await fixture(t, loopbackOrigin, true);
	const local = { origin: loopbackOrigin };
	const prompt = "/api/settings/prompts/shared/10-voice.md";
	const writes = [
		["PATCH", "/api/settings/general", '{"sounds":false}'],
		["PUT", "/api/settings/appearance", '{"background":"#0d1320"}'],
		["PUT", "/api/settings/agent", '{"rules":{"voice":["Use examples."]}}'],
		["PUT", "/api/settings/graph", '{"enabled":false}'],
		["PUT", prompt, '{"text":"Use examples."}'],
		["DELETE", prompt],
		["POST", "/api/rules", '{"action":"remove"}'],
		["DELETE", "/api/agent-notes?id=note_test"],
	] as const;
	for (const [method, path, body] of writes) {
		assert.equal((await call(path, local, method, body)).body, path);
		assert.equal((await call(path, {}, method, body)).status, 403);
	}
	assert.equal((await call("/api/rules")).body, "/api/rules");
	assert.equal((await call("/api/agent-notes")).body, "/api/agent-notes");
	assert.equal((await call("/api/settings/appearance", { origin: sharedOrigin }, "PUT", "{}")).status, 403);
	assert.equal((await call("/api/settings/providers", local, "PUT", "{}")).status, 404);
	assert.equal((await call("/api/agent-folder", local, "PATCH", "{}")).status, 404);
	assert.equal((await call("/api/web-search/key", local, "PUT", "{}")).status, 404);
	assert.equal((await call("/api/plugins", local, "POST", "{}")).status, 404);
});

test("lesson deletion reaches Study only from the laptop with a valid mode", socketTest, async t => {
	const { call } = await fixture(t, loopbackOrigin, true, undefined, { tailnetOrigin, tailnetLogin });
	const local = { origin: loopbackOrigin };
	const lesson = "/api/chats/chat_example";
	for (const mode of ["preserve-graph", "delete-nodes"]) {
		const target = `${lesson}?mode=${mode}`;
		const allowed = await call(target, local, "DELETE");
		assert.equal(allowed.status, 200);
		assert.equal(allowed.body, target);
		assert.equal((await call(target, { ...serveHeaders, origin: tailnetOrigin }, "DELETE")).status, 404);
	}
	const target = `${lesson}?mode=preserve-graph`;
	assert.equal((await call(target, {}, "DELETE")).status, 403);
	assert.equal((await call(target, { origin: sharedOrigin }, "DELETE")).status, 403);
	assert.equal((await call(target, local, "DELETE", "{}")).status, 404);
	for (const invalid of [lesson, `${lesson}?mode=all`, `${target}&mode=delete-nodes`, "/api/chats?mode=delete-nodes"]) {
		assert.equal((await call(invalid, local, "DELETE")).status, 404);
	}
});

test("key access still challenges browsers and accepts the current Study key", socketTest, async t => {
	const { call, keyFile } = await fixture(t, sharedOrigin, false);
	const refused = await call("/api/spaces");
	assert.equal(refused.status, 401);
	assert.equal(refused.headers["www-authenticate"], 'Basic realm="Godspeed Study"');
	const key = await readFile(keyFile, "utf8");
	const authorization = "Basic " + Buffer.from(`godspeed:${key}`).toString("base64");
	assert.equal((await call("/api/spaces", { authorization })).body, "/api/spaces");
	assert.equal((await call("/api/settings/prompts", { authorization })).status, 404);
	assert.equal((await call("/api/settings/appearance", { authorization, origin: sharedOrigin }, "PUT", "{}")).status, 404);
	assert.equal((await call("/api/agent/health", { authorization })).status, 404);
	assert.equal((await call("/api/agent/login", { authorization, origin: sharedOrigin }, "POST", "{}")).status, 404);
	assert.equal((await call("/api/chats/chat_example?mode=delete-nodes", { authorization, origin: sharedOrigin }, "DELETE")).status, 404);
});

test("local Study refuses a public HTTPS origin", () => {
	assert.throws(() => gateway({ publicOrigin: sharedOrigin, keyFile: "/key", socketPath: "/study.sock", localAccess: true }), /requires an HTTP loopback origin/);
});

test("tailnet Study requires an HTTPS Tailscale origin and a login in local mode", () => {
	const options = { publicOrigin: loopbackOrigin, keyFile: "/key", socketPath: "/study.sock", localAccess: true, tailnetOrigin, tailnetLogin };
	assert.throws(() => gateway({ ...options, localAccess: false }));
	assert.throws(() => gateway({ ...options, tailnetLogin: "" }));
	assert.throws(() => gateway({ ...options, tailnetOrigin: "" }));
	assert.throws(() => gateway({ ...options, tailnetOrigin: "http://study.private-example.ts.net" }));
	assert.throws(() => gateway({ ...options, tailnetOrigin: sharedOrigin }));
	assert.throws(() => gateway({ ...options, tailnetOrigin: `${tailnetOrigin}/space` }));
});

test("tailnet Study accepts only the owner's verified Serve requests", socketTest, async t => {
	const { call } = await fixture(t, loopbackOrigin, true, undefined, { tailnetOrigin, tailnetLogin });
	assert.equal((await call("/api/spaces")).body, "/api/spaces");
	assert.equal((await call("/api/spaces", serveHeaders)).body, "/api/spaces");
	assert.equal((await call("/api/spaces", { ...serveHeaders, origin: tailnetOrigin }, "POST", "{}")).status, 200);
	assert.equal((await call("/api/spaces", serveHeaders, "POST", "{}")).status, 403);
	for (const headers of [
		{ host: tailnetHost },
		{ ...serveHeaders, "tailscale-user-login": "other@example.test" },
		{ ...serveHeaders, "tailscale-user-login": [tailnetLogin, tailnetLogin] },
		{ ...serveHeaders, "tailscale-funnel-request": "?1" },
		{ ...serveHeaders, "x-forwarded-host": new URL(loopbackOrigin).host },
		{ ...serveHeaders, "x-forwarded-proto": "http" },
		{ ...serveHeaders, forwarded: "proto=https" },
		{ ...serveHeaders, origin: loopbackOrigin },
		{ ...serveHeaders, host: new URL(loopbackOrigin).host },
	]) {
		assert.equal((await call("/api/spaces", headers)).status, 403);
	}
	const bookmark = await call("/unlock", serveHeaders);
	assert.equal(bookmark.status, 303);
	assert.equal(bookmark.headers.location, "/");
});

test("tailnet Study keeps account setup and local settings off the shared route", socketTest, async t => {
	const requests: (string | undefined)[] = [];
	const account = createServer((req, res) => {
		requests.push(req.url);
		res.setHeader("content-type", "application/json").end('{"isolatedTutor":"enabled"}');
	});
	const { call } = await fixture(t, loopbackOrigin, true, account, { tailnetOrigin, tailnetLogin });
	const writing = { ...serveHeaders, origin: tailnetOrigin };
	assert.equal((await call("/api/agent/login", writing, "POST", "{}")).status, 404);
	assert.equal((await call("/api/settings/appearance", writing, "PUT", '{}')).status, 404);
	assert.equal((await call("/api/settings/prompts", serveHeaders)).status, 404);
	assert.equal((await call("/api/agent/health", writing, "POST", '{"op":"login"}')).status, 400);
	assert.deepEqual(requests, []);
	assert.deepEqual(JSON.parse((await call("/api/agent/health", serveHeaders)).body), { isolatedTutor: "enabled" });
	assert.deepEqual(JSON.parse((await call("/api/agent/health", writing, "POST", "{}")).body), { isolatedTutor: "enabled" });
	assert.deepEqual(requests, ["/status", "/status"]);
	const navigation = { ...serveHeaders, "sec-fetch-site": "cross-site", "sec-fetch-mode": "navigate", "sec-fetch-dest": "document" };
	assert.equal((await call("/", navigation)).body, "/");
	assert.equal((await call("/space", navigation)).body, "/space");
	assert.equal((await call("/api/spaces", navigation)).status, 403);
	assert.equal((await call("/space", { ...navigation, "sec-fetch-dest": "iframe" })).status, 403);
	assert.equal((await call("/space", { ...navigation, origin: tailnetOrigin })).status, 403);
});

test("local Teacher reports an unavailable account service", socketTest, async t => {
	const { call } = await fixture(t, loopbackOrigin, true);
	assert.deepEqual(JSON.parse((await call("/api/agent/health")).body), { isolatedTutor: "unavailable" });
	assert.equal((await call("/api/agent/login", { origin: loopbackOrigin }, "POST", "{}")).status, 503);
});

test("local Teacher exposes only account state and the OpenAI sign-in URL", socketTest, async t => {
	const redirectUri = "http://127.0.0.1:3229/auth/callback";
	const url = new URL("https://auth.openai.com/api/accounts/authorize");
	url.searchParams.set("redirect_uri", redirectUri);
	let startUrl = url.href;
	let signedIn = false;
	const operations: unknown[] = [];
	const account = teacherAccount({ redirectUri, tutorConfigured: false, subscription: async (operation: unknown) => {
		operations.push(operation);
		const value = (operation as { op: string }).op === "status"
			? { mode: "subscription", signedIn, planPermission: true, spendingLocked: true, accountKey: "private" }
			: { url: startUrl, verifier: "private" };
		return { status: 200, value };
	} });
	const { call } = await fixture(t, loopbackOrigin, true, account);
	const login = "/api/agent/login";
	assert.equal((await call(login)).status, 404);
	assert.equal((await call(login, {}, "POST", "{}")).status, 403);
	assert.equal((await call(login, { origin: sharedOrigin }, "POST", "{}")).status, 403);
	assert.equal((await call(login, { origin: loopbackOrigin }, "POST", '{"op":"logout"}')).status, 400);
	assert.equal((await call(login + "?op=start", { origin: loopbackOrigin }, "POST", "{}")).status, 404);
	assert.equal((await call("/subscription", { origin: loopbackOrigin }, "POST", "{}")).status, 404);
	assert.equal((await call("/api/agent/health", { "sec-fetch-site": "cross-site" })).status, 403);
	assert.deepEqual(operations, []);

	assert.deepEqual(JSON.parse((await call("/api/agent/health")).body), { isolatedTutor: "signedOut" });
	const started = await call(login, { origin: loopbackOrigin }, "POST", "{}");
	assert.equal(started.status, 200);
	assert.deepEqual(JSON.parse(started.body), { url: url.href });
	assert.deepEqual(operations, [{ op: "status" }, { op: "start", redirectUri, account: null }]);
	signedIn = true;
	assert.deepEqual(JSON.parse((await call("/api/agent/health", { origin: loopbackOrigin }, "POST", "{}")).body), { isolatedTutor: "spendingLocked" });
	startUrl = "https://auth.openai.com.example.test" + url.pathname + url.search;
	assert.equal((await call(login, { origin: loopbackOrigin }, "POST", "{}")).status, 503);
});

test("the OpenAI return can navigate only to the local Teacher page", socketTest, async t => {
	const { call } = await fixture(t, loopbackOrigin, true);
	const teacherPage = "/settings?section=teacher";
	const navigation = { "sec-fetch-site": "cross-site", "sec-fetch-mode": "navigate", "sec-fetch-dest": "document" };
	assert.equal((await call(teacherPage, navigation)).body, teacherPage);
	assert.equal((await call(teacherPage, { ...navigation, "sec-fetch-dest": "iframe" })).status, 403);
	assert.equal((await call("/api/agent/health", navigation)).status, 403);
});
