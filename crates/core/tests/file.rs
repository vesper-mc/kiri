mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use common::fresh_dir;
use kiri_core::file::{self, FileManager};

#[test]
fn get_joins_segments_below_the_root() {
    let files = FileManager::new("/data");
    assert_eq!(files.root(), PathBuf::from("/data"));
    assert_eq!(files.get(["a", "b.txt"]), PathBuf::from("/data/a/b.txt"));
    assert_eq!(files.get(Vec::<&str>::new()), PathBuf::from("/data"));
}

#[test]
fn relative_manager_is_rooted_one_level_deeper() {
    let files = FileManager::new("/data").relative("instances");
    assert_eq!(files.root(), PathBuf::from("/data/instances"));
    assert_eq!(files, FileManager::new("/data/instances"));
}

#[test]
fn mk_file_creates_parents_and_keeps_existing_contents() {
    let files = FileManager::new(fresh_dir("file-mk-file"));
    let created = files.mk_file(["a", "b", "log.txt"]).unwrap();
    assert!(created.is_file());

    fs::write(&created, "kept").unwrap();
    files.mk_file(["a", "b", "log.txt"]).unwrap();
    assert_eq!(fs::read_to_string(created).unwrap(), "kept");
}

#[test]
fn mkdirs_creates_nested_directories() {
    let files = FileManager::new(fresh_dir("file-mkdirs"));
    let created = files.mkdirs(["a", "b", "c"]).unwrap();
    assert!(created.is_dir());
    assert_eq!(created, files.get(["a", "b", "c"]));
}

#[test]
fn write_creates_and_replaces_without_leaving_a_temp_file() {
    let dir = fresh_dir("file-write");
    let target = dir.join("data.json");

    file::write(&target, "first").unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "first");

    file::write(&target, "second").unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "second");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn write_fails_without_a_parent_directory_and_leaves_nothing_behind() {
    let dir = fresh_dir("file-write-missing-parent");

    assert!(file::write(dir.join("missing").join("data.json"), "x").is_err());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn move_aside_renames_the_file_and_keeps_its_contents() {
    let dir = fresh_dir("file-move-aside");
    let target = dir.join("manifest.json");
    fs::write(&target, "broken").unwrap();

    let broken = file::move_aside(&target).unwrap();

    assert!(!target.exists());
    assert_eq!(fs::read_to_string(&broken).unwrap(), "broken");
    assert!(
        broken
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("manifest.json.broken-")
    );
}

#[test]
fn move_aside_fails_for_a_missing_file() {
    let dir = fresh_dir("file-move-aside-missing");
    assert!(file::move_aside(dir.join("nope.json")).is_err());
}

#[test]
fn with_suffix_appends_to_the_file_name() {
    assert_eq!(
        file::with_suffix(Path::new("a/b/client.jar"), ".part"),
        PathBuf::from("a/b/client.jar.part")
    );
}
