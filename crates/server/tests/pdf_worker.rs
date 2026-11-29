//! The packaged server can read a PDF from its child process without starting the HTTP server.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[test]
fn packaged_pdf_worker_extracts_an_ordinary_page() {
	let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
	let library_name = if cfg!(windows) { "pdfium.dll" } else if cfg!(target_os = "macos") { "libpdfium.dylib" } else { "libpdfium.so" };
	let library = std::env::var_os("LH_PDFIUM_PATH").map_or_else(|| repo.join(".stage").join(library_name), PathBuf::from);
	if !library.is_file() {
		eprintln!("skipped: PDFium test library not found");
		return;
	}
	let library = library.canonicalize().unwrap();
	let pdf = repo.join("crates/pdf/tests/fixtures/sample-3page.pdf");
	let scratch = std::env::temp_dir().join(format!("gs-pdf-worker-{}", gs_base::ids::uuid()));
	std::fs::create_dir(&scratch).unwrap();
	let mut command = Command::new(env!("CARGO_BIN_EXE_godspeed-server"));
	command.args(["--pdf-worker"]).arg(library).arg(pdf).current_dir(&scratch).env_clear()
		.env("HOME", &scratch).env("USERPROFILE", &scratch).env("LH_DATA_DIR", &scratch).env("LH_SHELL", "1").env("PORT", "0")
		.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
	#[cfg(windows)]
	if let Some(root) = std::env::var_os("SystemRoot") {
		command.env("SystemRoot", root);
	}
	let mut child = command.spawn().unwrap();
	child.stdin.take().unwrap().write_all(b"{\"operation\":\"extract\",\"page_spec\":\"2\"}\n").unwrap();
	let output = child.wait_with_output().unwrap();
	std::fs::remove_dir_all(scratch).unwrap();
	assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
	let reply = gs_json::parse(std::str::from_utf8(&output.stdout).unwrap()).unwrap();
	assert_eq!(reply["result"].as_str(), Some("--- Page 2 ---\nPhysics page: force equals mass times acceleration"));
	assert_eq!(reply["binary_lengths"].as_arr().unwrap().len(), 0);
}
