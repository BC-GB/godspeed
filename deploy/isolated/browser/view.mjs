import { readFileSync } from "node:fs";
import { gateway } from "./gateway.mjs";

// Compose keeps this process behind the inbound-only firewall and publishes its port to loopback.
const key = readFileSync("/key/browser", "utf8").trim();
gateway({
	publicOrigin: process.env.GODSPEED_PUBLIC_ORIGIN,
	socketPath: "/browser/http.sock",
	key,
}).listen(8080, "0.0.0.0");
