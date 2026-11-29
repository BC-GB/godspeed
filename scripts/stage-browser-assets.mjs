import { execFileSync } from "node:child_process";
import * as fs from "node:fs";
import * as path from "node:path";

const ROOT = path.resolve(import.meta.dirname, "..");
const STAGE = path.join(ROOT, ".stage");
const UI = path.join(ROOT, "dist-ui");

/** The pdf.js files crates/server/src/http/ui.rs serves (not its scripting engine), with their licenses. */
const PDFJS_FILES = [
	/^legacy\/build\/pdf\.worker\.min\.mjs$/,
	/^standard_fonts\/[A-Za-z0-9_-]+\.(pfb|ttf)$/,
	/^cmaps\/[A-Za-z0-9_-]+\.bcmap$/,
	/^iccs\/[A-Za-z0-9_-]+\.icc$/,
	/^wasm\/(jbig2|openjpeg|qcms_bg)\.wasm$/,
	/^wasm\/(jbig2|openjpeg)_nowasm_fallback\.js$/,
	/(^|\/)LICENSE[A-Z0-9_]*$/,
];

/** Build the UI and stage the PDF assets that the server serves. */
export function stageBrowserAssets() {
	execFileSync(process.execPath, [path.join(ROOT, "node_modules", "vite", "bin", "vite.js"), "build"], { cwd: ROOT, stdio: "inherit" });
	if (!fs.existsSync(path.join(UI, "index.html"))) throw new Error("dist-ui/index.html is missing after `vite build`.");

	// The repo's real data/ and the dev secrets must never ride along in the app. auth.json is the
	// retired API-key store: old checkouts may still hold one, so it stays refused.
	if (fs.existsSync(path.join(UI, "data"))) throw new Error("REFUSING: dist-ui holds a data/ folder, so session data would ship in the app.");
	const secret = /^(auth\.json|(chatgpt|github-copilot|xai)-credentials\.json.*|\.env|\.env\.local)$/;
	for (const file of fs.readdirSync(UI, { recursive: true })) {
		if (secret.test(path.basename(file))) throw new Error(`REFUSING: dist-ui holds ${file}, so a dev secret would ship in the app.`);
	}

	const pdfjs = path.join(ROOT, "node_modules", "pdfjs-dist");
	const pdfjsOut = path.join(STAGE, "pdfjs-dist");
	fs.rmSync(pdfjsOut, { recursive: true, force: true });
	let copied = 0;
	for (const file of fs.readdirSync(pdfjs, { recursive: true })) {
		const name = file.replaceAll("\\", "/");
		if (!PDFJS_FILES.some((pattern) => pattern.test(name))) continue;
		fs.mkdirSync(path.dirname(path.join(pdfjsOut, name)), { recursive: true });
		fs.copyFileSync(path.join(pdfjs, name), path.join(pdfjsOut, name));
		copied += 1;
	}
	if (!fs.existsSync(path.join(pdfjsOut, "legacy", "build", "pdf.worker.min.mjs"))) throw new Error("pdf.js's worker is missing, run `npm ci` first.");
	return copied;
}
