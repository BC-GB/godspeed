import { gateway } from "./gateway.mjs";

// Compose keeps this process behind the inbound-only firewall and publishes its port to loopback.
gateway({
	publicOrigin: process.env.GODSPEED_PUBLIC_ORIGIN,
	socketPath: "/browser/http.sock",
	teacherSocket: "/teacher/account.sock",
	keyFile: "/tmp/study-access-key",
	localAccess: process.env.GODSPEED_LOCAL_ACCESS === "1",
	tailnetOrigin: process.env.GODSPEED_TAILNET_ORIGIN,
	tailnetLogin: process.env.GODSPEED_TAILNET_LOGIN,
}).listen(8080, "0.0.0.0");
