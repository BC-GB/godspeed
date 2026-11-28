import { chmodSync, chownSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";

for (const dir of ["/data", "/browser", "/agent", "/key", "/broker", "/control", "/state", "/subscription", "/policy", "/egress", "/view-secret"]) {
	chmodSync(dir, 0o700);
	chownSync(dir, 1000, 1000);
}
for (const key of ["/key/browser", "/view-secret/token"]) {
	try {
		writeFileSync(key, randomBytes(32).toString("hex"), { flag: "wx", mode: 0o600 });
		chownSync(key, 1000, 1000);
	} catch (error) {
		if (error.code !== "EEXIST") throw error;
	}
}
