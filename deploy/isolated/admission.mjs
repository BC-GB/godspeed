import { randomUUID } from "node:crypto";
import { open, rename, rm } from "node:fs/promises";
import { request } from "node:http";

async function readJson(stream, maxBytes) {
	const buffers = [];
	let bytes = 0;
	for await (const buffer of stream) {
		bytes += buffer.length;
		if (bytes > maxBytes) throw new Error("Account response or approval is too large.");
		buffers.push(buffer);
	}
	return JSON.parse(Buffer.concat(buffers).toString("utf8"));
}

async function brokerStatus() {
	const payload = '{"op":"status"}';
	const response = await new Promise((resolve, reject) => {
		const outgoing = request({
			socketPath: "/control/admin.sock", method: "POST", path: "/subscription",
			headers: { "Content-Type": "application/json", "Content-Length": Buffer.byteLength(payload) },
		}, resolve);
		outgoing.setTimeout(5000, () => outgoing.destroy());
		outgoing.on("error", reject);
		outgoing.end(payload);
	});
	if (response.statusCode !== 200) throw new Error("The subscription broker is unavailable.");
	const status = await readJson(response, 65_536);
	if (status.mode !== "subscription") throw new Error("The broker is not using a ChatGPT subscription.");
	return status;
}

async function approve() {
	const record = await readJson(process.stdin, 4096);
	const status = await brokerStatus();
	if (!status.signedIn || !status.planPermission || !/^[a-f0-9]{64}$/.test(status.accountKey ?? "")) {
		throw new Error("The broker has no active account with ChatGPT plan permission.");
	}
	if (record?.version !== 2 || record.authorization !== "persistent-subscription-only" ||
		record.accountKey !== status.accountKey || record.paidCreditsDisabled !== true ||
		!/^[a-f0-9]{64}$/.test(record.evidenceSha256 ?? "") || !Number.isSafeInteger(record.verifiedAt) ||
		record.verifiedAt <= 0 || record.verifiedAt > Date.now() || Object.keys(record).length !== 6) {
		throw new Error("The approved record must match this account and registration and include the paid-credit evidence.");
	}

	const file = "/policy/plan-only.json";
	const temporary = file + "." + randomUUID();
	try {
		const fd = await open(temporary, "wx", 0o600);
		try {
			await fd.writeFile(JSON.stringify(record));
			await fd.sync();
		} finally {
			await fd.close();
		}
		await rename(temporary, file);
		const directory = await open("/policy", "r");
		try { await directory.sync(); } finally { await directory.close(); }
	} finally {
		await rm(temporary, { force: true });
	}

	const { spendingLocked, accountKey } = await brokerStatus();
	if (spendingLocked || accountKey !== record.accountKey) throw new Error("The broker has kept inference locked.");
	console.log("This Godspeed registration is approved for subscription-only inference.");
}

switch (process.argv[2]) {
	case "status": {
		const { signedIn, accountKey, planPermission, spendingLocked } = await brokerStatus();
		console.log(JSON.stringify({ signedIn, accountKey, planPermission, spendingLocked }));
		break;
	}
	case "approve":
		await approve();
		break;
	default:
		throw new Error("Specify status or approve.");
}
