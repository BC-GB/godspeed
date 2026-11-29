//! Linked file contents are read from a checked handle beneath the selected folder.

use std::fs::File;
use std::io;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use gs_agent::fs_tools::protected::Protected;
use gs_base::config::resolve;
use gs_base::hash::Hasher;
use gs_base::{fsx, tasks};
use gs_core::contracts::space::FILE_NOT_FOUND;
use gs_files::{MAX_SOURCE_FILE_BYTES, SOURCE_FILE_LIMIT};
use gs_json::Json;

use super::folder::stat_sig_from;
use super::space_card::space_file_path;
use crate::App;

/// An on-disk source for parsers that need names. A linked file's private copy
/// stays alive until every consumer finishes.
pub(crate) enum FileSource {
	Copied(PathBuf),
	Linked(LinkedSnapshot),
}

pub(crate) struct LinkedSnapshot {
	dir: PathBuf,
	path: PathBuf,
	pub(super) stat_sig: String,
	pub(super) digest: String,
}

impl LinkedSnapshot {
	pub(super) fn fingerprint(&self) -> &str {
		&self.digest[..16]
	}
}

pub(super) enum SourceStamp {
	Unknown,
	Missing,
	Observed(String),
}

pub(crate) struct SourceError {
	pub(super) message: String,
	pub(super) stamp: SourceStamp,
}

impl SourceError {
	fn failed(message: impl Into<String>) -> Self {
		Self { message: message.into(), stamp: SourceStamp::Unknown }
	}

	fn opening(error: &io::Error, message: String) -> Self {
		let stamp = if error.kind() == io::ErrorKind::NotFound { SourceStamp::Missing } else { SourceStamp::Unknown };
		Self { message, stamp }
	}
}

impl FileSource {
	pub(crate) async fn open(app: &App, record: &Json, file: &Json) -> Result<Self, SourceError> {
		if file["origin"].as_str() != Some("copied") {
			let (root, relative) = linked_names(record, file).ok_or_else(|| SourceError::failed(FILE_NOT_FOUND))?;
			let (root, relative) = (root.to_owned(), relative.to_owned());
			let (home, data, temp) = (app.paths.home.clone(), app.paths.data.clone(), app.paths.tmp.clone());
			let snapshot = tasks::spawn_blocking("linked-file", move || {
				let file = open_linked(&home, &data, &root, &relative)?;
				snapshot(file, &relative, &temp)
			}).await.map_err(|err| SourceError::failed(err.to_string()))??;
			Ok(Self::Linked(snapshot))
		} else {
			let path = space_file_path(app, record, file).map(PathBuf::from).ok_or_else(|| SourceError::failed(FILE_NOT_FOUND))?;
			let meta = path.metadata().map_err(|err| SourceError::opening(&err, FILE_NOT_FOUND.to_owned()))?;
			if !meta.is_file() {
				return Err(SourceError::failed(FILE_NOT_FOUND));
			}
			Ok(Self::Copied(path))
		}
	}

	pub(crate) fn path(&self) -> &Path {
		match self {
			Self::Copied(path) => path,
			Self::Linked(snapshot) => &snapshot.path,
		}
	}
}

impl Drop for LinkedSnapshot {
	fn drop(&mut self) {
		fsx::remove_leftover(&self.dir);
	}
}

fn linked_names<'a>(record: &'a Json, file: &'a Json) -> Option<(&'a Path, &'a Path)> {
	let root = record["linkedFolder"].as_str().filter(|path| !path.is_empty())?;
	let relative = file["path"].as_str().filter(|path| !path.is_empty())?;
	Some((Path::new(root), Path::new(relative)))
}

/// Reopens only the selected path. Choosing a folder resolves its spelling before it is saved.
pub(crate) fn linked_root(home: &Path, data: &Path, root: &Path) -> io::Result<PathBuf> {
	let root = resolve(root);
	let canonical = std::fs::canonicalize(&root).map(fsx::without_long_prefix)?;
	if canonical != root {
		return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the linked folder changed; pick it again"));
	}
	let protected = Protected::new(home, data);
	if protected.hides(&root)
		|| [home, data].iter().any(|path| {
			resolve(path).starts_with(&root) || std::fs::canonicalize(path).map(fsx::without_long_prefix).is_ok_and(|path| path.starts_with(&root))
		})
	{
		return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the linked folder is protected or contains a protected location"));
	}
	Ok(root)
}

pub(super) fn select_linked_root(home: &Path, data: &Path, root: &Path) -> io::Result<PathBuf> {
	let canonical = std::fs::canonicalize(root).map(fsx::without_long_prefix)?;
	if Protected::new(home, data).hides(&resolve(root)) {
		return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the linked folder is a protected location"));
	}
	linked_root(home, data, &canonical)
}

fn open_linked(home: &Path, data: &Path, root: &Path, relative: &Path) -> Result<File, SourceError> {
	let shown = root.join(relative);
	let policy = Protected::new(home, data);
	policy.refuse(&shown.to_string_lossy(), &shown).map_err(SourceError::failed)?;
	let absolute = linked_root(home, data, root).map_err(|err| SourceError::opening(&err, fsx::node_error_message(&err, "open", root)))?;
	fsx::ConfinedDir::open(&absolute).and_then(|dir| dir.open_file(relative)).map_err(|err| SourceError::opening(&err, fsx::node_error_message(&err, "open", &shown)))
}

/// Opens a registered source for consumers that can read directly from its handle.
pub(super) fn open_space_file(app: &App, record: &Json, file: &Json) -> Result<File, String> {
	if file["origin"].as_str() != Some("copied") {
		let (root, relative) = linked_names(record, file).ok_or(FILE_NOT_FOUND)?;
		return open_linked(&app.paths.home, &app.paths.data, root, relative).map_err(|err| err.message);
	}
	let path = space_file_path(app, record, file).ok_or(FILE_NOT_FOUND)?;
	File::open(&path).map_err(|err| fsx::node_error_message(&err, "open", Path::new(&path)))
}

fn snapshot(file: File, relative: &Path, temp: &Path) -> Result<LinkedSnapshot, SourceError> {
	let before = file.metadata().map_err(|err| SourceError::failed(err.to_string()))?;
	let stat_sig = stat_sig_from(&before);
	let failed = |message| SourceError { message, stamp: SourceStamp::Observed(stat_sig.clone()) };
	if before.len() > MAX_SOURCE_FILE_BYTES {
		return Err(failed(SOURCE_FILE_LIMIT.to_owned()));
	}
	let dir = fsx::make_temp_dir(temp, "godspeed-linked-").map_err(failed)?;
	let path = dir.join("source").with_extension(relative.extension().unwrap_or_default());
	match copy_content(file, &path, &stat_sig) {
		Ok(digest) => Ok(LinkedSnapshot { dir, path, stat_sig, digest }),
		Err(err) => {
			fsx::remove_leftover(&dir);
			Err(failed(err))
		}
	}
}

fn copy_content(mut file: File, path: &Path, stat_sig: &str) -> Result<String, String> {
	let mut output = File::options().write(true).create_new(true).open(path).map_err(|err| err.to_string())?;
	let mut hasher = Hasher::new();
	let mut chunk = vec![0; 64 * 1024];
	let mut total = 0u64;
	loop {
		let count = file.read(&mut chunk).map_err(|err| err.to_string())?;
		if count == 0 {
			break;
		}
		total += count as u64;
		if total > MAX_SOURCE_FILE_BYTES {
			return Err(SOURCE_FILE_LIMIT.to_owned());
		}
		let bytes = &chunk[..count];
		hasher.update(bytes);
		output.write_all(bytes).map_err(|err| err.to_string())?;
	}
	if stat_sig_from(&file.metadata().map_err(|err| err.to_string())?) != stat_sig {
		return Err("The linked file changed while it was being read. Try again once it has finished changing.".to_owned());
	}
	Ok(hasher.hex())
}
