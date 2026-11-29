//! Open and write regular files beneath an already approved directory.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io;
use std::path::{Component, Path};

use super::{temporary_name, write_opened};

/// A directory opened without following symbolic links in its path.
pub struct ConfinedDir(platform::Directory);

impl ConfinedDir {
	/// Opens the approved absolute path. If the caller permits a link in the learner's spelling,
	/// it must approve the canonical path first.
	pub fn open(root: &Path) -> io::Result<ConfinedDir> {
		platform::Directory::open(root).map(ConfinedDir)
	}

	/// Opens a subdirectory from this directory.
	pub fn open_dir(&self, relative: &Path) -> io::Result<ConfinedDir> {
		self.0.child(relative).map(ConfinedDir)
	}

	/// Opens a regular file without following links in the relative path.
	pub fn open_file(&self, relative: &Path) -> io::Result<File> {
		let (parents, name) = file_parts(relative)?;
		self.0.parents(&parents, false)?.file(name)
	}

	/// Lists names while this directory stays open. Callers open a name before reading its data.
	pub fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<OsString>> + '_> {
		self.0.entries()
	}

	/// Returns a directory as `Some(true)`, a regular file as `Some(false)`, and other entries as `None`.
	pub fn entry_kind(&self, name: &OsStr) -> io::Result<Option<bool>> {
		let (parents, leaf) = file_parts(Path::new(name))?;
		if !parents.is_empty() || leaf != name {
			return Err(invalid_path());
		}
		self.0.kind(name)
	}

	/// Creates missing parent directories within this directory and replaces the file atomically.
	pub fn write_text_atomic(&self, relative: &Path, text: &str) -> io::Result<()> {
		let (parents, name) = file_parts(relative)?;
		self.0.parents(&parents, true)?.write(name, &crate::text::utf8_bytes(text))
	}
}

fn invalid_path() -> io::Error {
	io::Error::new(io::ErrorKind::InvalidInput, "the file path does not stay inside the selected directory")
}

fn parts(path: &Path) -> io::Result<Vec<&OsStr>> {
	path.components().map(|part| match part {
		Component::Normal(name) if !cfg!(windows) || !name.to_string_lossy().contains(':') => Ok(name),
		_ => Err(invalid_path()),
	}).collect()
}

fn file_parts(path: &Path) -> io::Result<(Vec<&OsStr>, &OsStr)> {
	let mut parents = parts(path)?;
	let name = parents.pop().ok_or_else(invalid_path)?;
	Ok((parents, name))
}

#[cfg(unix)]
mod platform {
	use std::os::fd::OwnedFd;
	use std::os::unix::ffi::OsStrExt;

	use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, mkdirat, open, openat, renameat, statat, unlinkat};

	use super::*;

	const DIR_FLAGS: OFlags = OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::NOFOLLOW).union(OFlags::CLOEXEC);
	const FILE_FLAGS: OFlags = OFlags::RDONLY.union(OFlags::NOFOLLOW).union(OFlags::NONBLOCK).union(OFlags::NOCTTY).union(OFlags::CLOEXEC);

	pub(super) struct Directory(OwnedFd);

	fn child_at(dir: &OwnedFd, name: &OsStr, create: bool) -> io::Result<OwnedFd> {
		match openat(dir, name, DIR_FLAGS, Mode::empty()).map_err(io::Error::from) {
			Err(err) if create && err.kind() == io::ErrorKind::NotFound => {
				match mkdirat(dir, name, Mode::from_bits_truncate(0o777)).map_err(io::Error::from) {
					Ok(()) => {}
					Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
					Err(err) => return Err(err),
				}
				openat(dir, name, DIR_FLAGS, Mode::empty()).map_err(io::Error::from)
			}
			result => result,
		}
	}

	impl Directory {
		pub(super) fn open(root: &Path) -> io::Result<Self> {
			let relative = root.strip_prefix("/").map_err(|_| invalid_path())?;
			Self(open("/", DIR_FLAGS, Mode::empty())?).child(relative)
		}

		pub(super) fn child(&self, relative: &Path) -> io::Result<Self> {
			self.parents(&parts(relative)?, false)
		}

		pub(super) fn parents(&self, parents: &[&OsStr], create: bool) -> io::Result<Self> {
			let mut dir = openat(&self.0, ".", DIR_FLAGS, Mode::empty())?;
			for name in parents {
				dir = child_at(&dir, name, create)?;
			}
			Ok(Self(dir))
		}

		pub(super) fn file(&self, name: &OsStr) -> io::Result<File> {
			let fd = File::from(openat(&self.0, name, FILE_FLAGS, Mode::empty())?);
			if !fd.metadata()?.is_file() {
				return Err(io::Error::other("the path does not name a regular file"));
			}
			Ok(fd)
		}

		pub(super) fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<OsString>> + '_> {
			Ok(Dir::read_from(&self.0)?.filter_map(|entry| {
				let entry = match entry {
					Ok(entry) => entry,
					Err(err) => return Some(Err(err.into())),
				};
				let name = entry.file_name().to_bytes();
				(!matches!(name, b"." | b"..")).then(|| Ok(OsStr::from_bytes(name).to_os_string()))
			}))
		}

		pub(super) fn kind(&self, name: &OsStr) -> io::Result<Option<bool>> {
			let stat = statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW)?;
			Ok(match FileType::from_raw_mode(stat.st_mode) {
				FileType::Directory => Some(true),
				FileType::RegularFile => Some(false),
				_ => None,
			})
		}

		pub(super) fn write(&self, name: &OsStr, data: &[u8]) -> io::Result<()> {
			let temporary = temporary_name(name);
			let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
			let fd = File::from(openat(&self.0, &temporary, flags, Mode::from_bits_truncate(0o666))?);
			let result = write_opened(fd, |out| out.write_all(data)).and_then(|()| renameat(&self.0, &temporary, &self.0, name).map_err(io::Error::from));
			if result.is_err()
				&& let Err(err) = unlinkat(&self.0, &temporary, AtFlags::empty())
			{
				eprintln!("[files] could not remove a temporary file: {err}");
			}
			result
		}
	}
}

#[cfg(windows)]
mod platform {
	use std::fs::{OpenOptions, create_dir, read_dir, symlink_metadata};
	use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
	use std::path::PathBuf;
	use std::sync::Arc;

	use super::*;

	const REPARSE_POINT: u32 = 0x400;
	const BACKUP_SEMANTICS: u32 = 0x0200_0000;
	const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
	const SHARE_READ: u32 = 1;

	pub(super) struct Directory {
		path: PathBuf,
		locks: Vec<Arc<File>>,
	}

	fn open_directory(path: &Path) -> io::Result<File> {
		let dir = OpenOptions::new().read(true).share_mode(SHARE_READ).custom_flags(BACKUP_SEMANTICS | OPEN_REPARSE_POINT).open(path)?;
		let meta = dir.metadata()?;
		if !meta.is_dir() || meta.file_attributes() & REPARSE_POINT != 0 {
			return Err(io::Error::other("a parent directory cannot be a link"));
		}
		Ok(dir)
	}

	impl Directory {
		pub(super) fn open(root: &Path) -> io::Result<Self> {
			let mut parts = root.components();
			let Some(prefix @ Component::Prefix(_)) = parts.next() else { return Err(invalid_path()) };
			let Some(volume @ Component::RootDir) = parts.next() else { return Err(invalid_path()) };
			let mut path = PathBuf::from(prefix.as_os_str());
			path.push(volume.as_os_str());
			let locks = vec![Arc::new(open_directory(&path)?)];
			Self { path, locks }.child(parts.as_path())
		}

		pub(super) fn child(&self, relative: &Path) -> io::Result<Self> {
			self.parents(&parts(relative)?, false)
		}

		pub(super) fn parents(&self, parents: &[&OsStr], create: bool) -> io::Result<Self> {
			let mut path = self.path.clone();
			let mut locks = self.locks.clone();
			for name in parents {
				path.push(name);
				let lock = match open_directory(&path) {
					Err(err) if create && err.kind() == io::ErrorKind::NotFound => {
						match create_dir(&path) {
							Ok(()) => {}
							Err(err) if err.kind() == io::ErrorKind::AlreadyExists => {}
							Err(err) => return Err(err),
						}
						open_directory(&path)?
					}
					result => result?,
				};
				locks.push(Arc::new(lock));
			}
			Ok(Self { path, locks })
		}

		pub(super) fn file(&self, name: &OsStr) -> io::Result<File> {
			let file = OpenOptions::new().read(true).custom_flags(OPEN_REPARSE_POINT).open(self.path.join(name))?;
			let meta = file.metadata()?;
			if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 {
				return Err(io::Error::other("the path does not name a regular file"));
			}
			Ok(file)
		}

		pub(super) fn entries(&self) -> io::Result<impl Iterator<Item = io::Result<OsString>> + '_> {
			Ok(read_dir(&self.path)?.map(|entry| entry.map(|entry| entry.file_name())))
		}

		pub(super) fn kind(&self, name: &OsStr) -> io::Result<Option<bool>> {
			let metadata = symlink_metadata(self.path.join(name))?;
			if metadata.file_attributes() & REPARSE_POINT != 0 {
				return Ok(None);
			}
			Ok(if metadata.is_dir() { Some(true) } else if metadata.is_file() { Some(false) } else { None })
		}

		pub(super) fn write(&self, name: &OsStr, data: &[u8]) -> io::Result<()> {
			let temporary = self.path.join(temporary_name(name));
			let file = OpenOptions::new().write(true).create_new(true).open(&temporary)?;
			let result = write_opened(file, |out| out.write_all(data)).and_then(|()| super::super::rename_over(&temporary, &self.path.join(name)));
			if result.is_err()
				&& let Err(err) = std::fs::remove_file(&temporary)
			{
				eprintln!("[files] could not remove a temporary file: {err}");
			}
			result
		}
	}
}
