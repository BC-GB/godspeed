import { chmodSync, chownSync, closeSync, constants, fchownSync, fstatSync, linkSync, openSync, readSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { randomBytes } from "node:crypto";

for (const dir of ["/data", "/browser", "/agent", "/agent-key", "/key", "/broker", "/control", "/state", "/subscription", "/policy", "/egress", "/view-secret"]) {
	chmodSync(dir, 0o700);
	chownSync(dir, 1000, 1000);
}

function writeKey(path, value, publish) {
	const staged = `${path}.tmp-${randomBytes(8).toString("hex")}`;
	const file = openSync(staged, "wx", 0o600);
	try {
		try {
			writeFileSync(file, value);
			fchownSync(file, 1000, 1000);
		} finally {
			closeSync(file);
		}
		publish(staged, path);
	} finally {
		rmSync(staged, { force: true });
	}
}

function nativeKey(path) {
	try {
		writeKey(path, randomBytes(32).toString("hex"), linkSync);
	} catch (error) {
		if (error.code !== "EEXIST") throw error;
	}
	const file = openSync(path, constants.O_RDONLY | constants.O_NOFOLLOW | constants.O_NONBLOCK);
	try {
		const metadata = fstatSync(file);
		if (!metadata.isFile() || metadata.size > 128) throw new Error("Invalid native agent key file.");
		const bytes = Buffer.alloc(129);
		const length = readSync(file, bytes, 0, bytes.length, 0);
		const key = bytes.subarray(0, length).toString("utf8").trim();
		if (length > 128 || !/^[a-f0-9]{64}$/.test(key)) throw new Error("Invalid native agent key.");
		return key;
	} finally {
		closeSync(file);
	}
}

writeKey("/agent-key/token", nativeKey("/data/mcp-token"), renameSync);
for (const key of ["/key/browser", "/view-secret/token"]) {
	try {
		writeFileSync(key, randomBytes(32).toString("hex"), { flag: "wx", mode: 0o600 });
		chownSync(key, 1000, 1000);
	} catch (error) {
		if (error.code !== "EEXIST") throw error;
	}
}
