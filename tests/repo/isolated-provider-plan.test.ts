import assert from "node:assert/strict";
import { test } from "node:test";
import { withProviderPlan } from "../../deploy/isolated/provider-plan.mjs";

const original = `
  function policyOK(a) {
    if (!a?.access_token || !policyFile) return false;
    return true;
  }
  return policyOK;
`;

test("provider-managed usage still requires a signed-in account with plan permission", () => {
	const makePolicy = new Function("process", "policyFile", "requiredScopes", withProviderPlan(original));
	const scopes = ["resource.invoke", "chatgpt.tokens.use.direct"];
	const requiredScopes = (granted: string[]) => scopes.every(scope => granted.includes(scope));
	const connected = { access_token: "fixture", scopes };
	const providerPolicy = makePolicy({ env: { GODSPEED_PROVIDER_PLAN: "1" } }, null, requiredScopes);
	assert.equal(providerPolicy(connected), true);
	assert.equal(providerPolicy({ ...connected, scopes: [] }), false);
	assert.equal(providerPolicy({ scopes }), false);
	assert.equal(providerPolicy(null), false);
	const originalPolicy = makePolicy({ env: {} }, null, requiredScopes);
	assert.equal(originalPolicy(connected), false);
});

test("the Godspeed patch refuses an unrecognized broker policy", () => {
	assert.throws(() => withProviderPlan(""), /subscription policy changed/);
	assert.throws(() => withProviderPlan(original + original), /subscription policy changed/);
});
