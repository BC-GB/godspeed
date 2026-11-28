import { BROKER_REQUEST_MAX_BYTES, prepareBrokerRequestBody } from "/app/src/agent/broker-request-body.ts";
import { listen } from "./session-peer.mjs";

if (BROKER_REQUEST_MAX_BYTES !== 1024 * 1024) throw new Error("Unexpected LearnHarness request budget.");
listen({
	socketPath: "/session/runtime.sock",
	brokerSocket: "/broker/request.sock",
	model: process.env.GODSPEED_TEACHER_MODEL,
	prepare: prepareBrokerRequestBody,
});
