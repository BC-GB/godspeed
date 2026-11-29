import { createServer } from "node:http";

// The Study gateway only receives account state and a URL for OpenAI sign-in.
export function teacherAccount({ subscription, redirectUri, tutorConfigured }) {
	const server = createServer({ requestTimeout: 5_000, maxHeaderSize: 4_096 }, async (req, res) => {
		const reply = (status, value) => res.writeHead(status, { "Content-Type": "application/json", "Cache-Control": "no-store" }).end(JSON.stringify(value));
		const checking = req.method === "GET" && req.url === "/status";
		if (!checking && (req.method !== "POST" || req.url !== "/login")) return reply(404, {});
		if (Number(req.headers["content-length"] ?? 0) !== 0 || req.headers["transfer-encoding"]) return reply(400, {});
		try {
			if (checking) {
				const { status, value } = await subscription({ op: "status" });
				if (status !== 200 || value?.mode !== "subscription" || typeof value.signedIn !== "boolean" ||
					typeof value.planPermission !== "boolean" || typeof value.spendingLocked !== "boolean") throw new Error("Invalid account status");
				let isolatedTutor = "enabled";
				if (!value.signedIn) isolatedTutor = "signedOut";
				else if (!value.planPermission) isolatedTutor = "permissionRequired";
				else if (value.spendingLocked) isolatedTutor = "spendingLocked";
				else if (!tutorConfigured) isolatedTutor = "notStarted";
				return reply(200, { isolatedTutor });
			}

			const { status, value } = await subscription({ op: "start", redirectUri, account: null });
			if (status !== 200 || typeof value?.url !== "string") throw new Error("Sign-in did not start");
			const url = new URL(value.url);
			const redirects = url.searchParams.getAll("redirect_uri");
			if (url.origin !== "https://auth.openai.com" || url.pathname !== "/api/accounts/authorize" || url.username || url.password || url.hash ||
				redirects.length !== 1 || redirects[0] !== redirectUri) throw new Error("Unexpected sign-in URL");
			return reply(200, { url: url.href });
		} catch (error) {
			console.warn("Teacher account request failed", error?.code ?? error?.name ?? "Error");
			return checking ? reply(200, { isolatedTutor: "unavailable" }) : reply(503, { error: "Couldn't open ChatGPT sign-in. Try again." });
		}
	});
	server.maxConnections = 16;
	return server;
}
