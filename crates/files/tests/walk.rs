//! Folder walk and text-check details the golden cases don't reach.

mod support;

use std::fs;
use std::time::{Duration, SystemTime};

use gs_base::fsx::ConfinedDir;
use gs_files::text::TextChecks;
use gs_files::walk::{Skip, walk_linked_folder_where, walk_markdown_in};
use support::{TempDir, write};

fn set_modified(file: &std::path::Path, time: SystemTime) {
	fs::File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
}

#[test]
fn a_text_check_is_kept_while_size_and_time_stay_the_same() {
	let dir = TempDir::new();
	let file = dir.path().join("README");
	write(&file, "hello");
	let time = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
	set_modified(&file, time);
	let checks = TextChecks::default();
	let walk = || walk_linked_folder_where(dir.path(), &checks, &Skip::default(), |_| true).unwrap();
	assert_eq!(walk().files, ["README"]);

	write(&file, [0u8; 5]);
	set_modified(&file, time);
	assert_eq!(walk().files, ["README"], "same time and size: the old answer stands");

	set_modified(&file, time + Duration::from_secs(1));
	assert!(walk().files.is_empty(), "a new time means a new look");
}

#[test]
fn a_walk_does_not_follow_links_and_lists_in_folder_order() {
	let dir = TempDir::new();
	fs::create_dir(dir.path().join("b")).unwrap();
	write(dir.path().join("b/two.txt"), "2");
	write(dir.path().join("a.txt"), "1");
	#[cfg(unix)]
	std::os::unix::fs::symlink("b", dir.path().join("link")).unwrap();
	let walk = walk_linked_folder_where(dir.path(), &TextChecks::default(), &Skip::default(), |_| true).unwrap();
	assert_eq!(walk.files, ["a.txt", "b/two.txt"]);
	assert!(!walk.capped);
}

#[test]
fn a_missing_root_is_an_error_not_an_empty_folder() {
	let dir = TempDir::new();
	let err = walk_linked_folder_where(&dir.path().join("gone"), &TextChecks::default(), &Skip::default(), |_| true).unwrap_err();
	assert_eq!(err.kind(), std::io::ErrorKind::NotFound);
}

fn vault_tree() -> TempDir {
	let dir = TempDir::new();
	fs::create_dir_all(dir.path().join("CSE 21")).unwrap();
	fs::create_dir_all(dir.path().join("Other")).unwrap();
	write(dir.path().join("CSE 21/Sorting.md"), "godspeed's");
	write(dir.path().join("CSE 21/Mine.md"), "kept");
	write(dir.path().join("CSE 21/Extra.md"), "extra");
	write(dir.path().join("Other/Loose.md"), "loose");
	write(dir.path().join("Other/Written.md"), "written");
	write(dir.path().join("Top.md"), "top");
	dir
}

fn set(paths: &[&str]) -> std::collections::HashSet<String> {
	paths.iter().map(|p| (*p).to_owned()).collect()
}

#[test]
fn a_notes_folder_and_the_notes_godspeed_wrote_are_passed_over() {
	let dir = vault_tree();
	let skip = Skip { dirs: set(&["CSE 21"]), files: set(&["Other/Written.md"]), keep: set(&[]) };
	let walk = walk_linked_folder_where(dir.path(), &TextChecks::default(), &skip, |_| true).unwrap();
	assert_eq!(walk.files, ["Other/Loose.md", "Top.md"]);
}

#[test]
fn a_keep_note_is_read_even_inside_a_skipped_folder_or_on_the_skipped_list() {
	let dir = vault_tree();
	let skip = Skip { dirs: set(&["CSE 21"]), files: set(&["Other/Written.md", "Other/Loose.md"]), keep: set(&["CSE 21/Mine.md", "Other/Loose.md"]) };
	let walk = walk_linked_folder_where(dir.path(), &TextChecks::default(), &skip, |_| true).unwrap();
	assert_eq!(walk.files, ["CSE 21/Mine.md", "Other/Loose.md", "Top.md"]);
}

#[test]
fn a_markdown_walk_lists_only_md_files_up_to_the_cap_and_passes_over_hidden_folders() {
	let dir = vault_tree();
	fs::create_dir(dir.path().join(".obsidian")).unwrap();
	write(dir.path().join(".obsidian/Hidden.md"), "no");
	write(dir.path().join("Other/data.txt"), "no");
	let root = ConfinedDir::open(dir.path()).unwrap();
	let all = walk_markdown_in(&root, 100).unwrap();
	assert_eq!(all.files, ["CSE 21/Extra.md", "CSE 21/Mine.md", "CSE 21/Sorting.md", "Other/Loose.md", "Other/Written.md", "Top.md"]);
	assert!(!all.capped);
	let some = walk_markdown_in(&root, 4).unwrap();
	assert_eq!(some.files.len(), 4);
	assert!(some.capped);
}
