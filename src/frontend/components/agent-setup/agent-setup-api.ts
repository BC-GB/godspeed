/** The setup card's requests: signing the agent in, its code, Cancel and Update. Each resolves to
 *  its error line, or null. */
import { jsonInit, send, type WriteResult } from "@/frontend/lib/api";
import { openOutside } from "@/frontend/lib/open-outside";

const post = async (url: string, body: object = {}): Promise<WriteResult> => (await send(url, jsonInit("POST", body))).error;

/** Starts sign-in. Claude Code opens its own page. Browser Study returns to Settings in this tab. */
export async function startLogin(open: "same-tab" | "outside" | null): Promise<WriteResult> {
	const { error, body } = await send("/api/agent/login", jsonInit("POST", {}));
	if (error) return error;
	const url = (body as { url?: unknown } | null)?.url;
	if (open === "same-tab") {
		if (typeof url !== "string") return "Couldn't open ChatGPT sign-in. Try again.";
		window.location.assign(url);
	} else if (open === "outside" && typeof url === "string") openOutside(url);
	return null;
}

export const sendLoginCode = (code: string): Promise<WriteResult> => post("/api/agent/login/code", { code });
export const cancelLogin = (): Promise<WriteResult> => post("/api/agent/login/cancel");
export const startUpdate = (): Promise<WriteResult> => post("/api/agent/update");
