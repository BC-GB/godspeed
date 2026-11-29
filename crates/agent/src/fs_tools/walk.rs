//! Depth-first walk under a folder for find and grep.

use std::path::{Path, PathBuf};

use gs_base::clock;
use gs_base::fsx::ConfinedDir;
use gs_engine::turn::abort::Abort;

use super::fs_shared::{WALK_TIMEOUT_MS, sorted_entries};
use super::protected::Protected;

/// Folders never entered: dependencies and repository data, and the home folder's caches, app
/// support and trash. Only walks skip them; naming one as the path is allowed. Protected places
/// are skipped too, and refused when named.
const EXCLUDED_DIR_NAMES: [&str; 4] = ["node_modules", ".git", "Library", ".Trash"];

/// Why a walk ended early.
pub(super) struct Walked {
	pub timed_out: bool,
	pub aborted: bool,
}

struct Walk<'a, F> {
	abort: &'a Abort,
	guard: &'a Protected,
	/// The real form of the root, which every entry below it is a path under.
	real_root: PathBuf,
	deadline: i64,
	visit: F,
	out: Walked,
}

/// Visits every file under `root` (symlinks and other kinds are not followed) with its full
/// path (this OS's separators) and its path from `root` (`/` separators). `visit` returns true to stop. The walk
/// stops by itself after `WALK_TIMEOUT_MS` or when the abort fires, keeping what it found.
pub(crate) fn walk_files(root: &Path, directory: &ConfinedDir, abort: &Abort, guard: &Protected, visit: impl FnMut(&Path, &str) -> bool) -> Walked {
	let mut walk = Walk { abort, guard, real_root: root.to_path_buf(), deadline: clock::now_ms() + WALK_TIMEOUT_MS, visit, out: Walked { timed_out: false, aborted: false } };
	if abort.is_aborted() {
		walk.out.aborted = true;
		return walk.out;
	}
	walk.dir(directory, Path::new(""), "");
	walk.out
}

impl<F: FnMut(&Path, &str) -> bool> Walk<'_, F> {
	/// True when the walk must stop.
	fn stop(&mut self) -> bool {
		if clock::now_ms() > self.deadline {
			self.out.timed_out = true;
			return true;
		}
		if self.abort.is_aborted() {
			self.out.aborted = true;
			return true;
		}
		false
	}

	fn dir(&mut self, dir: &ConfinedDir, parent: &Path, relative: &str) -> bool {
		if self.stop() {
			return true;
		}
		let Ok(names) = sorted_entries(dir) else { return false };
		for name in names {
			if self.stop() {
				return true;
			}
			let Some(shown) = name.to_str() else { continue };
			let path = parent.join(&name);
			let full = self.real_root.join(&path);
			if self.guard.hides(&full) {
				continue;
			}
			let below = if relative.is_empty() { shown.to_owned() } else { format!("{relative}/{shown}") };
			match dir.entry_kind(&name) {
				Ok(Some(true)) if !EXCLUDED_DIR_NAMES.contains(&shown) => {
					if let Ok(child) = dir.open_dir(Path::new(&name))
						&& self.dir(&child, &path, &below)
					{
						return true;
					}
				}
				Ok(Some(false)) if (self.visit)(&full, &below) => return true,
				_ => {}
			}
		}
		false
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::fs_tools::protected::real_path;
	use crate::fs_tools::tests::TempDir;

	fn test_walk(root: &Path, abort: &Abort, guard: &Protected, visit: impl FnMut(&Path, &str) -> bool) -> Walked {
		let root = real_path(root);
		let dir = ConfinedDir::open(&root).unwrap();
		walk_files(&root, &dir, abort, guard, visit)
	}

	/// Protects what a home folder at `root` would, and `root/data`'s secrets.
	fn guard(root: &Path) -> Protected {
		Protected::new(root, &root.join("data"))
	}

	fn collect(root: &Path, abort: &Abort) -> (Vec<String>, Walked) {
		let mut seen = Vec::new();
		let out = test_walk(root, abort, &guard(root), |_, rel| {
			seen.push(rel.to_owned());
			false
		});
		(seen, out)
	}

	#[test]
	fn walks_in_name_order_and_skips_noise_and_links() {
		let dir = TempDir::new("walk");
		dir.put("b.txt", "");
		dir.put("a/z.txt", "");
		dir.put("a/node_modules/skip.txt", "");
		dir.put(".git/config", "");
		dir.put("Library/skip.txt", "");
		dir.put(".Trash/skip.txt", "");
		#[cfg(unix)]
		{
			dir.link("b.txt", "link.txt");
			dir.link("a", "linked-dir");
		}
		let (seen, out) = collect(dir.path(), &Abort::new());
		assert_eq!(seen, ["a/z.txt", "b.txt"]);
		assert!(!out.timed_out && !out.aborted);
	}

	#[test]
	fn protected_folders_and_env_files_are_skipped() {
		let dir = TempDir::new("walk-protected");
		dir.put("notes/a.txt", "");
		dir.put(".ssh/id_rsa", "");
		dir.put(".config/gcloud/credentials.db", "");
		dir.put(".config/other/ok.txt", "");
		dir.put("notes/.env", "");
		dir.put("notes/.env.local", "");
		dir.put(".claude/projects/x.jsonl", "");
		dir.put("data/search-key", "");
		dir.put("data/chats/c.json", "");
		let (seen, _) = collect(dir.path(), &Abort::new());
		assert_eq!(seen, [".config/other/ok.txt", "data/chats/c.json", "notes/a.txt"]);
		// A walk that starts inside a protected folder is the caller's refusal to make; a walk
		// below an ordinary folder still skips what is protected.
		assert_eq!(collect(&dir.path().join("notes"), &Abort::new()).0, ["a.txt"]);
	}

	#[test]
	#[cfg(unix)]
	fn a_walk_through_a_link_to_home_skips_what_home_protects() {
		let dir = TempDir::new("walk-home-link");
		dir.put("home/.ssh/id_rsa", "");
		dir.put("home/notes/a.txt", "");
		dir.link("home", "alias");
		let guard = Protected::new(&dir.path().join("home"), &dir.path().join("data"));
		let mut seen = Vec::new();
		test_walk(&dir.path().join("alias"), &Abort::new(), &guard, |_, rel| {
			seen.push(rel.to_owned());
			false
		});
		assert_eq!(seen, ["notes/a.txt"]);
	}

	#[test]
	fn full_paths_use_this_os_separator() {
		let dir = TempDir::new("walk-full");
		dir.put("a/z.txt", "");
		let mut seen = Vec::new();
		test_walk(dir.path(), &Abort::new(), &guard(dir.path()), |full, rel| {
			seen.push((full.to_path_buf(), rel.to_owned()));
			false
		});
		assert_eq!(seen, [(dir.path().join("a").join("z.txt"), "a/z.txt".to_owned())]);
	}

	#[test]
	fn the_root_may_be_a_noise_folder_and_a_link() {
		let dir = TempDir::new("walk-root");
		dir.put("node_modules/skip.txt", "");
		assert_eq!(collect(&dir.path().join("node_modules"), &Abort::new()).0, ["skip.txt"]);
		#[cfg(unix)]
		{
			dir.link("node_modules", "to-modules");
			assert_eq!(collect(&dir.path().join("to-modules"), &Abort::new()).0, ["skip.txt"]);
		}
	}

	#[test]
	fn a_visit_can_stop_the_walk() {
		let dir = TempDir::new("walk-stop");
		dir.put("a.txt", "");
		dir.put("b.txt", "");
		let mut count = 0;
		test_walk(dir.path(), &Abort::new(), &guard(dir.path()), |_, _| {
			count += 1;
			true
		});
		assert_eq!(count, 1);
	}

	#[test]
	fn an_abort_ends_the_walk_with_what_it_has() {
		let dir = TempDir::new("walk-abort");
		dir.put("a.txt", "");
		let abort = Abort::new();
		abort.abort();
		let (seen, out) = collect(dir.path(), &abort);
		assert!(seen.is_empty() && out.aborted);
	}

	#[test]
	fn unicode_names_and_missing_folders() {
		let dir = TempDir::new("walk-unicode");
		dir.put("日本語/ファイル.txt", "");
		dir.put("emoji \u{1f393}.txt", "");
		let (seen, _) = collect(dir.path(), &Abort::new());
		assert_eq!(seen, ["emoji \u{1f393}.txt", "日本語/ファイル.txt"]);
		assert_eq!(ConfinedDir::open(&dir.path().join("missing")).err().map(|err| err.kind()), Some(std::io::ErrorKind::NotFound));
	}
}
