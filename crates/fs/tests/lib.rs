use std::{
    fs,
    path::{Path, PathBuf},
};

use kiri_fs::{self, FileLock, FileManager, UnsafePath, safe_join, safe_segment};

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

    for bad in ["", "../x", "a/../b", "/abs", "a\\b", "a\0b"] {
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

#[test]
fn temp_path_produces_unique_paths_on_consecutive_calls() {
    let base = Path::new("/tmp/file.json");
    let first = kiri_fs::temp_path(base, "tmp");
    let second = kiri_fs::temp_path(base, "tmp");

    assert_ne!(first, second);
    assert!(
        first
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("file.json.tmp.")
    );
    assert!(
        second
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("file.json.tmp.")
    );
}

#[test]
fn write_private_writes_atomically_and_restricts_mode() {
    let dir = fresh_dir("file-write-private");
    let target = dir.join("secret.bin");

    kiri_fs::write_private(&target, "secret").unwrap();

    assert_eq!(fs::read_to_string(&target).unwrap(), "secret");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let mode = fs::metadata(&target).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
    }
}

#[test]
fn write_reader_replaces_existing_file_and_cleans_up_on_error() {
    struct FailingReader;

    impl std::io::Read for FailingReader {
        fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("read failed"))
        }
    }

    let dir = fresh_dir("file-write-reader");
    let target = dir.join("stream.bin");

    let first = kiri_fs::write_reader(&target, &mut std::io::Cursor::new("first")).unwrap();
    assert_eq!(first, 5);
    assert_eq!(fs::read_to_string(&target).unwrap(), "first");

    let second = kiri_fs::write_reader(&target, &mut std::io::Cursor::new("second")).unwrap();
    assert_eq!(second, 6);
    assert_eq!(fs::read_to_string(&target).unwrap(), "second");

    assert!(kiri_fs::write_reader(&target, &mut FailingReader).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "second");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn link_or_copy_replaces_atomically_and_preserves_target_on_missing_source() {
    let dir = fresh_dir("file-link-or-copy");
    let source = dir.join("source.bin");
    let target = dir.join("target.bin");
    fs::write(&source, "from-source").unwrap();

    kiri_fs::link_or_copy(&source, &target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "from-source");

    fs::write(&source, "updated").unwrap();
    kiri_fs::link_or_copy(&source, &target).unwrap();
    assert_eq!(fs::read_to_string(&target).unwrap(), "updated");

    assert!(kiri_fs::link_or_copy(dir.join("missing.bin"), &target).is_err());
    assert_eq!(fs::read_to_string(&target).unwrap(), "updated");
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

#[cfg(unix)]
#[test]
fn replace_symlink_creates_keeps_and_replaces_atomically() {
    let dir = fresh_dir("file-replace-symlink");
    let link = dir.join("current");

    kiri_fs::replace_symlink("target-a", &link).unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("target-a"));

    kiri_fs::replace_symlink("target-a", &link).unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("target-a"));

    kiri_fs::replace_symlink("target-b", &link).unwrap();
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("target-b"));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
}

#[test]
fn move_aside_produces_distinct_paths_in_succession() {
    let dir = fresh_dir("file-move-aside-distinct");
    let target = dir.join("manifest.json");

    fs::write(&target, "one").unwrap();
    let first = kiri_fs::move_aside(&target).unwrap();

    fs::write(&target, "two").unwrap();
    let second = kiri_fs::move_aside(&target).unwrap();

    assert_ne!(first, second);
    assert_eq!(fs::read_to_string(&first).unwrap(), "one");
    assert_eq!(fs::read_to_string(&second).unwrap(), "two");
}

#[test]
fn file_lock_exclusive_serializes_concurrent_writers() {
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };

    let dir = fresh_dir("file-lock-exclusive");
    let lock_path = dir.join("state.lock");
    let active = Arc::new(AtomicUsize::new(0));
    let max_active = Arc::new(AtomicUsize::new(0));
    let handles: Vec<_> = (0..4)
        .map(|_| {
            let lock_path = lock_path.clone();
            let active = Arc::clone(&active);
            let max_active = Arc::clone(&max_active);
            std::thread::spawn(move || {
                for _ in 0..10 {
                    let _lock = kiri_fs::FileLock::exclusive(&lock_path).unwrap();
                    let current = active.fetch_add(1, Ordering::SeqCst) + 1;
                    max_active.fetch_max(current, Ordering::SeqCst);
                    std::thread::sleep(std::time::Duration::from_millis(2));
                    active.fetch_sub(1, Ordering::SeqCst);
                }
            })
        })
        .collect();

    for handle in handles {
        handle.join().unwrap();
    }

    assert_eq!(max_active.load(Ordering::SeqCst), 1);
}

#[test]
fn file_lock_shared_allows_concurrent_readers_and_blocks_writer() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    let dir = fresh_dir("file-lock-shared");
    let lock_path = dir.join("state.lock");
    let first = kiri_fs::FileLock::shared(&lock_path).unwrap();
    let second = kiri_fs::FileLock::shared(&lock_path).unwrap();
    let acquired = Arc::new(AtomicBool::new(false));
    let acquired_by_thread = Arc::clone(&acquired);
    let thread_lock = lock_path;
    let writer = std::thread::spawn(move || {
        let _exclusive = kiri_fs::FileLock::exclusive(&thread_lock).unwrap();
        acquired_by_thread.store(true, Ordering::SeqCst);
    });

    std::thread::sleep(std::time::Duration::from_millis(50));
    assert!(!acquired.load(Ordering::SeqCst));
    drop(first);
    std::thread::sleep(std::time::Duration::from_millis(20));
    assert!(!acquired.load(Ordering::SeqCst));
    drop(second);

    writer.join().unwrap();
    assert!(acquired.load(Ordering::SeqCst));
}

#[test]
fn copy_dir_copies_nested_files_independently() {
    let dir = fresh_dir("copy-dir-nested");
    let source = dir.join("source");
    let target = dir.join("target");
    fs::create_dir_all(source.join("saves/world")).unwrap();
    fs::write(source.join("options.txt"), "gamma:1.0").unwrap();
    fs::write(source.join("saves/world/level.dat"), "original").unwrap();

    kiri_fs::copy_dir(&source, &target).unwrap();

    assert_eq!(
        fs::read_to_string(target.join("options.txt")).unwrap(),
        "gamma:1.0"
    );
    assert_eq!(
        fs::read_to_string(target.join("saves/world/level.dat")).unwrap(),
        "original"
    );
    fs::write(target.join("saves/world/level.dat"), "modified").unwrap();
    assert_eq!(
        fs::read_to_string(source.join("saves/world/level.dat")).unwrap(),
        "original"
    );
}

#[test]
fn copy_dir_errors_when_source_is_missing() {
    let dir = fresh_dir("copy-dir-missing");
    let result = kiri_fs::copy_dir(dir.join("missing"), dir.join("target"));

    assert!(result.is_err());
}

#[cfg(unix)]
#[test]
fn copy_dir_preserves_symlinks_without_following_them() {
    use std::os::unix::fs::symlink;

    let dir = fresh_dir("copy-dir-symlinks");
    let source = dir.join("source");
    let target = dir.join("target");
    let external = dir.join("external.txt");
    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(&external, "outside").unwrap();
    symlink(&external, source.join("file-link")).unwrap();
    symlink(&source, source.join("nested/loop-link")).unwrap();

    kiri_fs::copy_dir(&source, &target).unwrap();

    assert!(
        fs::symlink_metadata(target.join("file-link"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(target.join("file-link")).unwrap(), external);
    assert!(
        fs::symlink_metadata(target.join("nested/loop-link"))
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_link(target.join("nested/loop-link")).unwrap(),
        source
    );
}

#[test]
fn copy_dir_with_uses_the_given_copy_for_files_at_every_depth() {
    let dir = fresh_dir("copy-dir-with");
    let source = dir.join("source");
    let target = dir.join("target");
    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(source.join("a.txt"), "a").unwrap();
    fs::write(source.join("nested/b.txt"), "b").unwrap();

    kiri_fs::copy_dir_with(&source, &target, &|_| false, &|_, to| {
        fs::write(to, "replaced")
    })
    .unwrap();

    assert_eq!(
        fs::read_to_string(target.join("a.txt")).unwrap(),
        "replaced"
    );
    assert_eq!(
        fs::read_to_string(target.join("nested/b.txt")).unwrap(),
        "replaced"
    );
}

#[test]
fn copy_dir_with_skips_by_the_path_below_the_source() {
    let dir = fresh_dir("copy-dir-skip");
    let source = dir.join("source");
    let target = dir.join("target");
    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(source.join("a.txt"), "a").unwrap();
    fs::write(source.join("nested/a.txt"), "a").unwrap();

    kiri_fs::copy_dir_with(&source, &target, &|path| path == "a.txt", &|from, to| {
        fs::copy(from, to).map(|_| ())
    })
    .unwrap();

    assert!(!target.join("a.txt").exists());
    assert!(target.join("nested/a.txt").is_file());
}

#[cfg(unix)]
#[test]
fn copied_relative_symlinks_still_reach_their_target() {
    use std::os::unix::fs::symlink;

    let dir = fresh_dir("copy-dir-relative-symlinks");
    let source = dir.join("source");
    let target = dir.join("elsewhere/deeper/target");
    fs::create_dir_all(source.join("nested")).unwrap();
    fs::write(dir.join("outside.txt"), "outside").unwrap();
    fs::write(source.join("inside.txt"), "inside").unwrap();
    symlink("../inside.txt", source.join("nested/inside-link")).unwrap();
    symlink("../../outside.txt", source.join("nested/outside-link")).unwrap();

    kiri_fs::copy_dir(&source, &target).unwrap();

    assert_eq!(
        fs::read_link(target.join("nested/inside-link")).unwrap(),
        Path::new("../inside.txt")
    );
    assert_eq!(
        fs::read_to_string(target.join("nested/outside-link")).unwrap(),
        "outside"
    );
}

#[test]
fn try_locks_report_a_held_lock_instead_of_waiting() {
    let path = fresh_dir("file-lock-try").join("state.lock");

    let shared = FileLock::try_shared(&path).unwrap();
    assert!(shared.is_some());
    assert!(FileLock::try_shared(&path).unwrap().is_some());
    assert!(FileLock::try_exclusive(&path).unwrap().is_none());

    drop(shared);
    let exclusive = FileLock::try_exclusive(&path).unwrap();
    assert!(exclusive.is_some());
    assert!(FileLock::try_shared(&path).unwrap().is_none());
}

#[test]
fn file_names_stay_readable_and_never_leave_the_directory() {
    [
        ("Survival", "Survival"),
        ("Mein Überleben 🌲", "Mein Überleben 🌲"),
        ("a/b\\c:d", "a-b-c-d"),
        ("../escape", "-escape"),
        ("what?\n", "what--"),
        (".hidden. ", "hidden"),
        ("...", "_"),
        ("", "_"),
        ("con", "con_"),
        ("NUL.tar.gz", "NUL_.tar.gz"),
        ("com1", "com1_"),
        ("LPT²", "LPT²_"),
        ("com10", "com10"),
        ("COM", "COM"),
        ("console", "console"),
    ]
    .iter()
    .for_each(|(text, expected)| assert_eq!(kiri_fs::to_file_name(text), *expected));
}

#[cfg(unix)]
#[test]
fn an_inheritable_lock_is_kept_by_a_child_process() {
    use std::process::{Command, Stdio};

    let lock_path = fresh_dir("file-lock-inheritable").join("state.lock");
    let lock = kiri_fs::FileLock::exclusive(&lock_path).unwrap();
    let inherited = lock.inheritable().unwrap();
    let mut child = Command::new("cat").stdin(Stdio::piped()).spawn().unwrap();
    drop(inherited);
    drop(lock);

    let while_running = kiri_fs::FileLock::try_exclusive(&lock_path).unwrap();
    child.wait().unwrap();
    let afterwards = kiri_fs::FileLock::try_exclusive(&lock_path).unwrap();

    assert!(while_running.is_none());
    assert!(afterwards.is_some());
}
