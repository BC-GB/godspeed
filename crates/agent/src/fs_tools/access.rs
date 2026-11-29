//! File roots granted to one lesson. All file contents go through a no-follow open relative to a
//! granted root. A tool argument can choose a path within a grant, but it cannot create a grant.

use std::fs::File;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use gs_base::config::{Paths, home_dir, is_absolute, resolve};
use gs_base::fsx::{self, ConfinedDir};

use super::fs_shared::resolve_source_path;
use super::protected::{Protected, real_path};

#[derive(Clone, Default)]
pub struct FileAccess {
	roots: Arc<[PathBuf]>,
}

impl FileAccess {
	pub fn new(roots: impl IntoIterator<Item = PathBuf>) -> Self {
		let home = real_path(&home_dir());
		let data = real_path(&Paths::from_env().data);
		let roots = roots.into_iter().filter(|path| path.is_absolute()).map(|path| real_path(&path)).filter(|path| !home.starts_with(path) && !data.starts_with(path)).collect();
		Self { roots }
	}

	/// Opens a caller-supplied path within the grants, using the application's protected paths.
	pub fn open_allowed_file(&self, given: &str, guard: &Protected) -> Result<File, String> {
		let path = self.path(given, guard)?;
		self.open(&path)
	}

	/// Resolves a granted directory and verifies it can be opened by the confined directory reader.
	pub fn approved_directory(&self, given: &str, guard: &Protected) -> Result<PathBuf, String> {
		let path = self.path(given, guard)?;
		self.directory(&path).map_err(|err| fsx::node_error_message(&err, "opendir", &path))?;
		Ok(path)
	}

	pub(crate) fn path(&self, given: &str, guard: &Protected) -> Result<PathBuf, String> {
		let path = if is_absolute(given) || given == "~" || given.starts_with("~/") || given.starts_with("~\\") {
			resolve_source_path(Some(given))
		} else if let Some(root) = self.roots.first() {
			root.join(given)
		} else {
			return Err(outside());
		};
		guard.refuse(given, &path)?;
		let path = real_path(&resolve(&path));
		if guard.hides(&path) {
			return Err(format!("Access denied: {given} is a protected location."));
		}
		self.root_for(&path)?;
		Ok(path)
	}

	pub(crate) fn open(&self, path: &Path) -> Result<File, String> {
		let (root, relative) = self.root_for(path)?;
		let op = if path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")) { "stat" } else { "open" };
		ConfinedDir::open(root).and_then(|dir| dir.open_file(relative)).map_err(|e| {
			if self.directory(path).is_ok() {
				"EISDIR: illegal operation on a directory, read".to_owned()
			} else if path.symlink_metadata().is_ok_and(|meta| meta.file_type().is_symlink()) && matches!(path.try_exists(), Ok(false)) {
				fsx::node_error_message(&std::io::ErrorKind::NotFound.into(), op, path)
			} else {
				fsx::node_error_message(&e, op, path)
			}
		})
	}

	pub(super) fn directory(&self, path: &Path) -> std::io::Result<ConfinedDir> {
		let (root, relative) = self.root_for(path).map_err(std::io::Error::other)?;
		ConfinedDir::open(root)?.open_dir(relative)
	}

	fn root_for<'a, 'b>(&'a self, path: &'b Path) -> Result<(&'a Path, &'b Path), String> {
		self.roots.iter().filter_map(|root| path.strip_prefix(root).ok().map(|relative| (root.as_path(), relative))).max_by_key(|(root, _)| root.components().count()).ok_or_else(outside)
	}
}

fn outside() -> String {
	"Access denied: choose a path within this lesson's working folder, attachments, or space files.".to_owned()
}
