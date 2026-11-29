//! The ls tool: one folder's entries, sorted without regard to case, folders marked with `/`.

use std::path::Path;
use std::sync::Arc;

use gs_base::{fsx, locale};
use gs_engine::turn::tool::Tool;
use gs_json::Json;

use super::access::FileAccess;
use super::fs_shared::{cap_output, existing_dir, off_thread, output_limit, sorted_entries};
use super::protected::Protected;
use crate::tools::fn_tool::FnTool;
use gs_core::session::schema::{self, integer, string};

const DEFAULT_LIMIT: usize = 500;

pub fn ls_tool(access: FileAccess) -> Arc<dyn Tool> {
	let parameters = schema::object(
		&[],
		vec![
			("path", string("Directory to list (default: the lesson's working folder)")),
			("limit", integer(1, "Maximum number of entries to return (default: 500)")),
		],
	);
	FnTool::server(
		"ls",
		format!(
			"List directory contents. Returns entries sorted alphabetically, with '/' suffix for directories. Includes dotfiles. Output is truncated to {DEFAULT_LIMIT} entries or {} (whichever is hit first).",
			output_limit()
		),
		parameters,
		move |args, _ctx| {
			let access = access.clone();
			async move {
				let given = args["path"].str_or_empty().to_owned();
				let limit = args["limit"].as_i64().map_or(DEFAULT_LIMIT, |l| l.max(0) as usize);
				off_thread(move || {
					let guard = Protected::current();
					let dir = access.path(&given, &guard)?;
					list(&dir, limit, &guard, &access)
				}).await
			}
		},
	).into_arc()
}

fn list(dir: &Path, limit: usize, guard: &Protected, access: &FileAccess) -> Result<Json, String> {
	existing_dir(dir)?;
	let failed = |e| format!("Cannot read directory: {}", fsx::node_error_message(&e, "scandir", dir));
	let directory = access.directory(dir).map_err(failed)?;
	let mut entries = sorted_entries(&directory).map_err(failed)?;
	// Case-insensitive; names that differ only in case keep their byte order.
	entries.sort_by(|a, b| locale::compare(&a.to_string_lossy().to_lowercase(), &b.to_string_lossy().to_lowercase()));

	let mut lines: Vec<String> = Vec::new();
	let mut limit_reached = false;
	for name in &entries {
		let path = dir.join(name);
		if guard.hides(&path) {
			continue;
		}
		if lines.len() >= limit {
			limit_reached = true;
			break;
		}
		let name_text = name.to_string_lossy();
		let kind = match directory.entry_kind(name) {
			Ok(Some(kind)) => Some(kind),
			Ok(None) => path.to_str().and_then(|path| access.path(path, guard).ok())
				.and_then(|target| std::fs::symlink_metadata(target).ok())
				.filter(|meta| meta.is_dir() || meta.is_file())
				.map(|meta| meta.is_dir()),
			Err(_) => None,
		};
		if let Some(is_dir) = kind {
			lines.push(if is_dir { format!("{name_text}/") } else { name_text.into_owned() });
		}
	}
	if lines.is_empty() {
		return Ok(Json::Str("Directory is empty".to_owned()));
	}
	let (content, truncated) = cap_output(&lines);
	let mut notices = Vec::new();
	if limit_reached {
		notices.push(format!("{limit} entries limit"));
	}
	if truncated {
		notices.push(format!("{} limit", output_limit()));
	}
	Ok(Json::Str(if notices.is_empty() { content } else { format!("{content}\n\n[Truncated: {}]", notices.join(", ")) }))
}
