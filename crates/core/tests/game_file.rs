mod common;

use std::{
    fs::{self, File},
    io::Write,
    path::Path,
    time::{Duration, SystemTime},
};

use flate2::{Compression, write::GzEncoder};
use kiri_core::{
    Error,
    game_file::{GameFileKind, find, list, read_text},
};

fn write_aged(path: &Path, contents: &[u8], age: u64) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut file = File::create(path).unwrap();
    file.write_all(contents).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(age))
        .unwrap();
}

#[test]
fn files_are_listed_newest_first_by_kind() {
    let game_dir = common::fresh_dir("game_file_list");
    write_aged(&game_dir.join("logs/old.log.gz"), b"", 50);
    write_aged(&game_dir.join("logs/latest.log"), b"now", 1);
    write_aged(&game_dir.join("logs/notes.md"), b"", 1);
    write_aged(&game_dir.join("screenshots/a.png"), b"", 1);
    let names = |kind| -> Vec<String> {
        list(&game_dir, kind)
            .unwrap()
            .into_iter()
            .map(|file| file.name)
            .collect()
    };

    assert_eq!(names(GameFileKind::Log), ["latest.log", "old.log.gz"]);
    assert_eq!(names(GameFileKind::Screenshot), ["a.png"]);
    assert!(names(GameFileKind::CrashReport).is_empty());
}

#[test]
fn find_returns_the_named_or_the_newest_file() {
    let game_dir = common::fresh_dir("game_file_find");
    write_aged(&game_dir.join("crash-reports/a.txt"), b"a", 50);
    write_aged(&game_dir.join("crash-reports/b.txt"), b"b", 1);
    let find = |name| find(&game_dir, GameFileKind::CrashReport, name);

    assert_eq!(find(None).unwrap().name, "b.txt");
    assert_eq!(find(Some("a.txt")).unwrap().size, 1);
    assert!(matches!(
        find(Some("../a.txt")),
        Err(Error::NotFound {
            what: "crash report",
            ..
        })
    ));
}

#[test]
fn compressed_logs_are_readable() {
    let game_dir = common::fresh_dir("game_file_read");
    let mut encoder = GzEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(b"yesterday").unwrap();
    write_aged(
        &game_dir.join("logs/old.log.gz"),
        &encoder.finish().unwrap(),
        9,
    );
    write_aged(&game_dir.join("logs/latest.log"), b"today \xFF", 1);
    let read = |name| read_text(&find(&game_dir, GameFileKind::Log, Some(name)).unwrap()).unwrap();

    assert_eq!(read("old.log.gz"), "yesterday");
    assert_eq!(read("latest.log"), "today \u{FFFD}");
}
