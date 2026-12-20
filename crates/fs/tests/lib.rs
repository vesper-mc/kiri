use std::{
    fs,
    path::{Path, PathBuf},
};

use kiri_fs::{self, FileManager, UnsafePath, safe_join, safe_segment};

fn fresh_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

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

    kiri_fs::write(&target, "first").unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "first");

    kiri_fs::write(&target, "second").unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "second");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn write_fails_without_a_parent_directory_and_leaves_nothing_behind() {
    let dir = fresh_dir("file-write-missing-parent");

    assert!(kiri_fs::write(dir.join("missing").join("data.json"), "x").is_err());
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
}

#[test]
fn move_aside_renames_the_file_and_keeps_its_contents() {
    let dir = fresh_dir("file-move-aside");
    let target = dir.join("manifest.json");
    fs::write(&target, "broken").unwrap();

    let broken = kiri_fs::move_aside(&target).unwrap();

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
    assert!(kiri_fs::move_aside(dir.join("nope.json")).is_err());
}

#[test]
fn with_suffix_appends_to_the_file_name() {
    assert_eq!(
        kiri_fs::with_suffix(Path::new("a/b/client.jar"), ".part"),
        PathBuf::from("a/b/client.jar.part")
    );
}

#[test]
fn safe_join_allows_relative_normal_paths_and_rejects_escapes() {
    let root = Path::new("/data/kiri");
    assert_eq!(
        safe_join(root, "com/mojang/brigadier.jar").unwrap(),
        PathBuf::from("/data/kiri/com/mojang/brigadier.jar")
    );

    for bad in ["", "../x", "a/../b", "/abs", "a\\b"] {
        assert_eq!(
            safe_join(root, bad),
            Err(UnsafePath {
                path: bad.to_owned(),
            })
        );
    }
}

#[test]
fn safe_segment_allows_plain_names_and_rejects_traversal() {
    assert_eq!(safe_segment("1.20.1").unwrap(), "1.20.1");

    for bad in ["", ".hidden", "../x", "a/b", "a\\b", "a\0b", "a..b"] {
        assert_eq!(
            safe_segment(bad),
            Err(UnsafePath {
                path: bad.to_owned(),
            })
        );
    }
}

#[test]
fn unsafe_path_formats_cleanly() {
    let error = UnsafePath {
        path: "../escape".to_owned(),
    };
    assert_eq!(error.to_string(), "unsafe path: ../escape");
}
