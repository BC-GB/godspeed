import { readFile } from "node:fs/promises";
import { BROKER_REQUEST_MAX_BYTES, prepareBrokerRequestBody } from "/app/src/agent/broker-request-body.ts";
import { worker } from "./worker.mjs";

if (BROKER_REQUEST_MAX_BYTES !== 1024 * 1024) throw new Error("Unexpected LearnHarness request budget.");
const { GODSPEED_WORK_SOCKET, GODSPEED_BROKER_SOCKET, GODSPEED_TOKEN_FILE, GODSPEED_TEACHER_MODEL, GODSPEED_TEACHER_ROLE } = process.env;
const abort = new AbortController();
process.once("SIGTERM", () => abort.abort());
process.once("SIGINT", () => abort.abort());
try {
	const token = (await readFile(GODSPEED_TOKEN_FILE, "utf8")).trim();
	const serve = worker({
		workSocket: GODSPEED_WORK_SOCKET, brokerSocket: GODSPEED_BROKER_SOCKET, token,
		model: GODSPEED_TEACHER_MODEL, helper: GODSPEED_TEACHER_ROLE === "helper",
		prepareRequest: prepareBrokerRequestBody,
	});
	while (!abort.signal.aborted) await serve(abort.signal);
} catch (error) {
	if (!abort.signal.aborted) {
		console.error("Godspeed tutor stopped. " + (error instanceof SyntaxError ? "A reply was not valid JSON." : error.message));
		process.exitCode = 1;
	}
}
