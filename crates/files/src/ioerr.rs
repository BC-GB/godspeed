//! Node's words for a failed file read: `open` names the path, a failed `read` (a folder opens
//! fine and fails there, as can a Drive file that is offline) names none.

use std::io::{self, Read};
use std::path::Path;

use gs_base::fsx::node_error_message;

use crate::{MAX_SOURCE_FILE_BYTES, SOURCE_FILE_LIMIT};

pub(crate) fn open_failed(err: &io::Error, path: &Path) -> String {
	node_error_message(err, "open", path)
}

pub(crate) fn read_failed(err: &io::Error) -> String {
	let message = node_error_message(err, "read", Path::new(""));
	message.strip_suffix(" ''").map_or_else(|| message.clone(), str::to_owned)
}

/// A source file's bytes, bounded even if the file grows during the read.
pub(crate) fn read_file(path: &Path) -> Result<Vec<u8>, String> {
	read_file_limited(path, MAX_SOURCE_FILE_BYTES, SOURCE_FILE_LIMIT)
}

pub(crate) fn read_file_limited(path: &Path, limit: u64, limit_error: &str) -> Result<Vec<u8>, String> {
	let file = std::fs::File::open(path).map_err(|e| open_failed(&e, path))?;
	read_opened_limited(file, limit, limit_error)
}

pub(crate) fn read_opened_limited(file: std::fs::File, limit: u64, limit_error: &str) -> Result<Vec<u8>, String> {
	if file.metadata().map_err(|e| read_failed(&e))?.len() > limit {
		return Err(limit_error.to_owned());
	}
	let mut bytes = Vec::new();
	file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| read_failed(&e))?;
	if bytes.len() as u64 > limit {
		return Err(limit_error.to_owned());
	}
	Ok(bytes)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_failed_read_names_no_path() {
		let dir = std::env::temp_dir();
		if cfg!(unix) {
			assert_eq!(read_file(&dir), Err("EISDIR: illegal operation on a directory, read".to_owned()));
		}
		let gone = dir.join(format!("gs-files-gone-{}", gs_base::ids::uuid()));
		assert_eq!(read_file(&gone), Err(format!("ENOENT: no such file or directory, open '{}'", gone.display())));
		assert_eq!(read_failed(&io::Error::from(io::ErrorKind::PermissionDenied)), "EACCES: permission denied, read");
	}
}
