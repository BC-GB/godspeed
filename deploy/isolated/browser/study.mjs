import { spawn } from "node:child_process";
import { once } from "node:events";
import { mkdir, rename, rm, writeFile } from "node:fs/promises";
import { setTimeout as pause } from "node:timers/promises";
import { privateRelay } from "./relay.mjs";

process.umask(0o077);
const app = "/opt/godspeed";
const home = "/tmp/godspeed-home";
const gatewaySocket = "/browser/http.sock";
const agentSocket = "/agent/http.sock";
const tokenFile = "/agent/token";
const tempToken = "/agent/token.next";
await mkdir(home, { recursive: true });
for (const path of [gatewaySocket, agentSocket, tokenFile, tempToken]) await rm(path, { force: true });

const server = spawn(app + "/godspeed-server", {
	cwd: app,
	env: { PATH: process.env.PATH, HOME: home, LH_DATA_DIR: "/data", PORT: "3000", TOKIO_WORKER_THREADS: "4" },
	stdio: ["pipe", "ignore", "inherit"],
});
const relays = [];
let stopping = false;
function stop() {
	stopping = true;
	for (const relay of relays) relay.close();
	if (server.exitCode === null && server.signalCode === null) server.kill("SIGTERM");
}
process.once("SIGTERM", stop);
process.once("SIGINT", stop);
server.once("error", (error) => {
	console.error("Could not start the Godspeed server.", error.code);
	process.exit(1);
});
server.once("exit", (status) => {
	process.exit(process.exitCode || (stopping ? 0 : status || 1));
});

try {
	let token;
	for (let attempt = 0; attempt < 40 && !stopping; attempt++) {
		try {
			const response = await fetch("http://127.0.0.1:3000/api/mcp-access", { signal: AbortSignal.timeout(1000) });
			if (response.ok) token = (await response.json()).token;
			else await response.body?.cancel();
		} catch {
			// The HTTP server is still starting.
		}
		if (typeof token === "string" && token.length >= 32) break;
		await pause(250);
	}
	if (stopping) await once(server, "exit");
	if (typeof token !== "string" || token.length < 32) throw new Error("Godspeed did not provide a native connection token.");

	const setup = "http://127.0.0.1:3000/api/vault";
	const current = await fetch(setup, { signal: AbortSignal.timeout(5000) });
	if (!current.ok) throw new Error("Godspeed could not read the private notes configuration.");
	const { folder } = await current.json();
	if (folder === null) {
		await mkdir("/data/notes", { recursive: true, mode: 0o700 });
		const saved = await fetch(setup, {
			method: "PATCH", headers: { "Content-Type": "application/json" },
			body: JSON.stringify({ path: "/data/notes" }), signal: AbortSignal.timeout(5000),
		});
		if (!saved.ok) throw new Error("Godspeed could not initialize its private notes folder.");
		await saved.body?.cancel();
	}

	await writeFile(tempToken, token, { flag: "wx", mode: 0o600 });
	await rename(tempToken, tokenFile);
	for (const path of [gatewaySocket, agentSocket]) {
		const relay = privateRelay(path);
		relays.push(relay);
		await once(relay, "listening");
	}
	console.log("Godspeed study and private relays are ready.");
} catch (error) {
	console.error("Godspeed preview startup failed.", error.message);
	process.exitCode = 1;
	stop();
}
