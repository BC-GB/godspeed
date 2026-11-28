import { gateway } from "./gateway.mjs";

// Compose keeps this process behind the inbound-only firewall and publishes its port to loopback.
gateway({
	publicOrigin: process.env.GODSPEED_PUBLIC_ORIGIN,
	socketPath: "/browser/http.sock",
	keyFile: "/tmp/study-access-key",
}).listen(8080, "0.0.0.0");
