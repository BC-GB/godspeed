import assert from "node:assert/strict";
import { once } from "node:events";
import { mkdtemp, readFile, rmdir, unlink } from "node:fs/promises";
import { createServer, request, type IncomingHttpHeaders, type OutgoingHttpHeaders, type Server } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test, type TestContext } from "node:test";
import { gateway } from "../../deploy/isolated/browser/gateway.mjs";

const loopbackOrigin = "http://godspeed.localhost:3228";
const sharedOrigin = "https://study.example.test";
const socketTest = { skip: process.platform === "win32", timeout: 5_000 };

async function fixture(t: TestContext, origin: string, localAccess: boolean) {
	const directory = await mkdtemp(join(tmpdir(), "godspeed-gateway-"));
	const socketPath = join(directory, "study.sock");
	const keyFile = join(directory, "key");
	const upstream = createServer((req, res) => res.end(req.url)).listen(socketPath);
	const view = gateway({ publicOrigin: origin, keyFile, socketPath, localAccess }).listen(0, "127.0.0.1");
	const close = (server: Server) => new Promise<void>(resolve => server.close(() => resolve()));
	t.after(async () => {
		await Promise.all([close(view), close(upstream)]);
		if (!localAccess) await unlink(keyFile);
		await rmdir(directory);
	});
	await Promise.all([once(upstream, "listening"), once(view, "listening")]);
	const address = view.address();
	assert.ok(address && typeof address !== "string");
	const { port } = address;
	const host = new URL(origin).host;
	function call(path: string, headers: OutgoingHttpHeaders = {}, method = "GET") {
		return new Promise<{ status: number | undefined; headers: IncomingHttpHeaders; body: string }>((resolve, reject) => {
			const req = request({ hostname: "127.0.0.1", port, path, method, headers: { host, ...headers }, agent: false }, res => {
				let body = "";
				res.setEncoding("utf8");
				res.on("data", (chunk: string) => { body += chunk; });
				res.on("end", () => resolve({ status: res.statusCode, headers: res.headers, body }));
				res.on("error", reject);
			});
			req.on("error", reject).end();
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

test("key access still challenges browsers and accepts the current Study key", socketTest, async t => {
	const { call, keyFile } = await fixture(t, sharedOrigin, false);
	const refused = await call("/api/spaces");
	assert.equal(refused.status, 401);
	assert.equal(refused.headers["www-authenticate"], 'Basic realm="Godspeed Study"');
	const key = await readFile(keyFile, "utf8");
	const authorization = "Basic " + Buffer.from(`godspeed:${key}`).toString("base64");
	assert.equal((await call("/api/spaces", { authorization })).body, "/api/spaces");
});

test("local Study refuses a public HTTPS origin", () => {
	assert.throws(() => gateway({ publicOrigin: sharedOrigin, keyFile: "/key", socketPath: "/study.sock", localAccess: true }), /requires an HTTP loopback origin/);
});
