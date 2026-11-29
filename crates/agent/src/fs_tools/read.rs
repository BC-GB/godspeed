//! The read tool: a text file by lines (2000 lines or 50 KB at most per call, with a notice
//! saying where to continue) or an image as an attachment the model sees.

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::Arc;

use gs_base::{fsx, text};
use gs_engine::turn::tool::Tool;
use gs_engine::turn::tool_execute::{Image, ImageFileResult};
use gs_json::Json;
use gs_media::attach::normalize_image;

use super::access::FileAccess;
use super::fs_shared::{MAX_OUTPUT_BYTES, format_size, off_thread, output_limit, read_error};
use super::protected::Protected;
use crate::tools::fn_tool::FnTool;
use gs_core::session::schema::{self, integer, string_min};

const MAX_LINES: usize = 2000;
const MAX_INPUT_BYTES: u64 = 16 * 1024 * 1024;
const INPUT_LIMIT_MESSAGE: &str = "That file is larger than the 16 MiB limit for the read tool.";

/// Pictures the model can look at, by extension. Learner files are study material, so the
/// extension is enough.
fn is_image(ext: &str) -> bool {
	matches!(ext, ".jpg" | ".jpeg" | ".png" | ".gif" | ".webp" | ".bmp")
}

pub fn read_tool(access: FileAccess) -> Arc<dyn Tool> {
	let parameters = schema::object(
		&["path"],
		vec![
			("path", string_min(1, "Path to the file to read (relative or absolute)")),
			("offset", integer(1, "Line number to start reading from (1-indexed)")),
			("limit", integer(1, "Maximum number of lines to read")),
		],
	);
	FnTool::server(
		"read",
		format!("Read the contents of a file. Supports text files and images (jpg, png, gif, webp, bmp). Images are sent as attachments. For text files, output is truncated to {MAX_LINES} lines or {} (whichever is hit first). Use offset/limit for large files. When you need the full file, continue with offset until complete.", output_limit()),
		parameters,
		move |args, _ctx| {
			let access = access.clone();
			async move {
				let given = args["path"].str_or_empty().to_owned();
				let (offset, limit) = (args["offset"].as_i64(), args["limit"].as_i64());
				off_thread(move || {
					let file = access.path(&given, &Protected::current())?;
					let open = access.open(&file)?;
					read(&file, open, offset, limit)
				}).await
			}
		},
	).into_arc()
}

fn read(file: &Path, open: std::fs::File, offset: Option<i64>, limit: Option<i64>) -> Result<Json, String> {
	let name = file.file_name().unwrap_or_default().to_string_lossy();
	let ext = file.extension().map_or_else(String::new, |ext| format!(".{}", ext.to_string_lossy().to_ascii_lowercase()));
	let image = is_image(&ext);
	let pdf = ext == ".pdf";
	let metadata = open.metadata().map_err(|e| fsx::node_error_message(&e, "stat", file))?;
	if !metadata.is_file() && !metadata.is_dir() {
		return Err("Only regular files can be read.".to_owned());
	}
	if pdf {
		return Ok(Json::Str(format!("{name} is a binary file ({}), not readable as text. For a PDF, dispatch a pdf job if you have that tool.", format_size(metadata.len()))));
	}

	let mut reader = BufReader::with_capacity(8192, open);
	if !image && reader.fill_buf().map_err(|e| read_error(&e, file))?.contains(&0) {
		return Ok(Json::Str(format!("{name} is a binary file ({}), not readable as text.", format_size(metadata.len()))));
	}
	if metadata.len() > MAX_INPUT_BYTES {
		return Err(INPUT_LIMIT_MESSAGE.to_owned());
	}
	let mut bytes = Vec::new();
	// A file can grow after the metadata check.
	reader.take(MAX_INPUT_BYTES + 1).read_to_end(&mut bytes).map_err(|e| read_error(&e, file))?;
	if bytes.len() as u64 > MAX_INPUT_BYTES {
		return Err(INPUT_LIMIT_MESSAGE.to_owned());
	}
	if image {
		// The same shrinking and re-encoding a learner's attached picture gets.
		let picture = normalize_image(&name, &bytes)?;
		let text = format!("Read image file [{}] \u{2014} {name} ({}), attached as an image.", picture.mime_type, format_size(picture.bytes.len() as u64));
		return Ok(ImageFileResult { text, images: vec![Image { data: gs_base::base64::encode(&picture.bytes), mime_type: picture.mime_type.to_owned() }], details: None }.into());
	}
	read_text_slice(&text::from_utf8_lossy(&bytes), offset, limit).map(Json::Str)
}

/// The lines asked for, cut at the 2000-line and 50 KB ceilings with a notice that says where
/// to continue.
fn read_text_slice(content: &str, offset: Option<i64>, limit: Option<i64>) -> Result<String, String> {
	let lines = content.split('\n');
	let total = lines.clone().count();
	let start = offset.map_or(0, |o| (o - 1).max(0) as usize);
	if start >= total {
		return Err(format!("Offset {} is beyond end of file ({total} lines total)", offset.unwrap_or(0)));
	}
	// An explicit limit first (never beyond the end), then the line ceiling.
	let end = limit.map_or(total, |l| total.min(start.saturating_add(l.max(0) as usize)));
	if start == end {
		return Ok(String::new());
	}
	let mut window = lines.skip(start);
	let mut truncated_by = (end - start > MAX_LINES).then_some("lines");
	let mut selected = Vec::new();
	let mut bytes = 0;
	for line in window.clone().take((end - start).min(MAX_LINES)) {
		bytes += line.len() + usize::from(!selected.is_empty());
		if bytes > MAX_OUTPUT_BYTES {
			truncated_by = Some("bytes");
			break;
		}
		selected.push(line);
	}
	let limit_text = output_limit();
	if selected.is_empty() {
		// One line is over the cap by itself: show its head (cut on a UTF-8 boundary) and point
		// past it, so the next read never repeats.
		let line = window.next().unwrap_or_default().as_bytes();
		let mut cut = MAX_OUTPUT_BYTES;
		while cut > 0 && (line[cut] & 0xc0) == 0x80 {
			cut -= 1;
		}
		let next = if start + 1 < total { format!(" Use offset={} to continue.]", start + 2) } else { "]".to_owned() };
		return Ok(format!(
			"{}\n\n[Line {} is {}, over the {limit_text} limit; showing its first {limit_text}.{next}",
			text::from_utf8_lossy(&line[..cut]),
			start + 1,
			format_size(line.len() as u64)
		));
	}
	let body = selected.join("\n");
	let shown_to = start + selected.len();
	Ok(match truncated_by {
		None if total > shown_to => format!("{body}\n\n[{} more lines in file. Use offset={} to continue.]", total - shown_to, shown_to + 1),
		None => body,
		Some(why) => {
			let reason = if why == "lines" { format!("{MAX_LINES} line limit") } else { format!("{limit_text} limit") };
			format!("{body}\n\n[Showing lines {}-{shown_to} of {total} ({reason}). Use offset={} to continue.]", start + 1, shown_to + 1)
		}
	})
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::fs_tools::tests::TempDir;

	#[test]
	fn read_rejects_a_file_past_its_input_budget() {
		let dir = TempDir::new("input-budget");
		let path = dir.path().join("sample.png");
		std::fs::File::create(&path).unwrap().set_len(MAX_INPUT_BYTES + 1).unwrap();
		assert_eq!(read(&path, std::fs::File::open(&path).unwrap(), None, None), Err(INPUT_LIMIT_MESSAGE.to_owned()));
	}

	#[test]
	fn a_short_file_comes_back_whole() {
		assert_eq!(read_text_slice("a\nb\nc", None, None).unwrap(), "a\nb\nc");
	}

	#[test]
	fn offset_and_limit_say_where_to_continue() {
		assert_eq!(read_text_slice("a\nb", None, Some(0)).unwrap(), "");
		assert_eq!(read_text_slice("a\nb\nc\nd", Some(2), Some(2)).unwrap(), "b\nc\n\n[1 more lines in file. Use offset=4 to continue.]");
		assert_eq!(read_text_slice("a\nb", Some(3), None).unwrap_err(), "Offset 3 is beyond end of file (2 lines total)");
	}

	#[test]
	fn a_trailing_newline_counts_an_empty_last_line() {
		assert_eq!(read_text_slice("a\n", None, None).unwrap(), "a\n");
		assert_eq!(read_text_slice("a\n", Some(2), None).unwrap(), "");
	}

	#[test]
	fn two_thousand_lines_is_the_ceiling() {
		let content = (1..=2500).map(|n| n.to_string()).collect::<Vec<_>>().join("\n");
		let out = read_text_slice(&content, None, None).unwrap();
		assert!(out.ends_with("2000\n\n[Showing lines 1-2000 of 2500 (2000 line limit). Use offset=2001 to continue.]"));
	}

	#[test]
	fn fifty_kb_is_the_other_ceiling() {
		let content = vec!["x".repeat(999); 100].join("\n");
		let out = read_text_slice(&content, None, None).unwrap();
		assert!(out.ends_with("\n\n[Showing lines 1-51 of 100 (50.0KB limit). Use offset=52 to continue.]"));
	}

	#[test]
	fn one_huge_line_shows_its_head_and_points_past_it() {
		let content = format!("{}\nnext", "\u{e9}".repeat(40_000));
		let out = read_text_slice(&content, None, None).unwrap();
		let (head, notice) = out.split_once("\n\n[").unwrap();
		assert_eq!(head.chars().count(), 25_600);
		assert_eq!(notice, "Line 1 is 78.1KB, over the 50.0KB limit; showing its first 50.0KB. Use offset=2 to continue.]");
		let last = read_text_slice(&"y".repeat(60_000), None, None).unwrap();
		assert!(last.ends_with("showing its first 50.0KB.]"));
	}
}
