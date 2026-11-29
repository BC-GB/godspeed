import { readFileSync, writeFileSync } from "node:fs";
import { pathToFileURL } from "node:url";

const start = "  function policyOK(a) {\n    if (!a?.access_token || !policyFile) return false;";

// Patch only the pinned broker in the Godspeed build. Its account, scope and model checks still apply.
export function withProviderPlan(source) {
	if (!source.includes(start) || source.indexOf(start) !== source.lastIndexOf(start)) {
		throw new Error("The pinned broker's subscription policy changed. Review the Godspeed patch.");
	}
	return source.replace(start, `  function policyOK(a) {
    if (process.env.GODSPEED_PROVIDER_PLAN === '1') return Boolean(a?.access_token) && requiredScopes(a.scopes ?? []);
    if (!a?.access_token || !policyFile) return false;`);
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
	const file = "/upstream/subscription.mjs";
	writeFileSync(file, withProviderPlan(readFileSync(file, "utf8")));
}
