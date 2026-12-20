use std::fs;

use kiri_cli::shell::history::{self, Direction, History, MAX_ENTRIES, first_word};

fn history(lines: &[&str]) -> History {
    History::from_lines(lines.iter().copied())
}

fn older(history: &mut History, text: &str) -> Option<String> {
    history.search(Direction::Older, text, text.len(), 0)
}

#[test]
fn empty_lines_and_lines_starting_with_a_space_are_not_recorded() {
    let mut history = History::default();

    assert!(!history.add(""));
    assert!(!history.add("   "));
    assert!(!history.add(" secret"));
    assert!(history.add("versions"));
}

#[test]
fn a_repeat_of_the_newest_entry_is_not_recorded() {
    let mut history = History::default();

    assert!(history.add("versions"));
    assert!(!history.add("versions"));
    assert!(history.add("loaders fabric"));
    assert!(history.add("versions"));
}

#[test]
fn only_the_newest_entries_are_kept() {
    let lines: Vec<String> = (0..MAX_ENTRIES + 5)
        .map(|number| format!("run {number}"))
        .collect();
    let mut history = History::from_lines(lines.iter().map(String::as_str));

    let mut seen = 0;
    let mut last = String::new();
    while let Some(entry) = history.search(Direction::Older, "", 0, 0) {
        last = entry;
        seen += 1;
        history.browsed(0);
    }

    assert_eq!(seen, MAX_ENTRIES);
    assert_eq!(last, "run 5");
}

#[test]
fn the_legacy_header_is_skipped() {
    let mut history = history(&["#V2", "versions"]);

    assert_eq!(older(&mut history, "").as_deref(), Some("versions"));
    history.browsed(0);
    assert_eq!(older(&mut history, "versions"), None);
}

#[test]
fn searching_older_walks_back_through_the_entries() {
    let mut history = history(&["one", "two", "three"]);

    assert_eq!(older(&mut history, "").as_deref(), Some("three"));
    history.browsed(0);
    assert_eq!(older(&mut history, "three").as_deref(), Some("two"));
}

#[test]
fn searching_with_text_at_the_cursor_end_only_finds_entries_starting_with_it() {
    let mut history = history(&["run 1.20", "versions", "run 1.19"]);

    assert_eq!(older(&mut history, "run").as_deref(), Some("run 1.19"));
    history.browsed(0);
    assert_eq!(older(&mut history, "run 1.19").as_deref(), Some("run 1.20"));
    history.browsed(0);
    assert_eq!(older(&mut history, "run 1.20"), None);
}

#[test]
fn searching_newer_returns_the_typed_text_after_the_newest_entry() {
    let mut history = history(&["one", "two"]);

    assert_eq!(older(&mut history, "").as_deref(), Some("two"));
    history.browsed(0);
    assert_eq!(
        history.search(Direction::Newer, "two", 3, 0).as_deref(),
        Some("")
    );
}

#[test]
fn searching_newer_without_a_search_does_nothing() {
    let mut history = history(&["one"]);

    assert_eq!(history.search(Direction::Newer, "x", 1, 0), None);
}

#[test]
fn an_edit_after_browsing_starts_a_new_search() {
    let mut history = history(&["one", "two"]);

    assert_eq!(older(&mut history, "").as_deref(), Some("two"));
    history.browsed(0);
    assert_eq!(
        history.search(Direction::Older, "o", 1, 1).as_deref(),
        Some("one")
    );
}

#[test]
fn the_hint_is_the_rest_of_the_newest_entry_with_that_start() {
    let history = history(&["versions all", "versions snapshot", "run"]);

    assert_eq!(history.hint("versions", 0), Some(" snapshot"));
    assert_eq!(history.hint("versions all", 0), None);
    assert_eq!(history.hint("", 0), None);
    assert_eq!(history.hint("nothing", 0), None);
}

#[test]
fn there_is_no_hint_while_browsing() {
    let mut history = history(&["versions all"]);
    older(&mut history, "ver");
    history.browsed(7);

    assert_eq!(history.hint("versions", 7), None);
    assert_eq!(history.hint("versions", 8), Some(" all"));
}

#[test]
fn first_word_takes_the_leading_space_and_the_word() {
    assert_eq!(first_word(" add main"), " add");
    assert_eq!(first_word("ersions"), "ersions");
    assert_eq!(first_word(""), "");
}

#[test]
fn appended_lines_are_loaded_again() {
    let file =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-history-roundtrip/history");
    let _ = fs::remove_dir_all(file.parent().unwrap());

    history::append(&file, "versions").unwrap();
    history::append(&file, "run 1.20.1").unwrap();
    let mut loaded = history::load(&file);

    assert_eq!(older(&mut loaded, "").as_deref(), Some("run 1.20.1"));
}

#[test]
fn a_missing_history_file_is_an_empty_history() {
    let file =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-history-missing/history");

    let mut loaded = history::load(&file);

    assert_eq!(older(&mut loaded, ""), None);
}

#[test]
fn load_recovers_valid_lines_around_invalid_utf8() {
    let file = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join("cli-history-invalid-utf8/history");
    let _ = fs::remove_dir_all(file.parent().unwrap());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, b"versions\n\xff\xfe\nrun 1.20.1\n").unwrap();

    let mut loaded = history::load(&file);

    assert_eq!(older(&mut loaded, "").as_deref(), Some("run 1.20.1"));
    loaded.reset();
    assert_eq!(older(&mut loaded, "ver").as_deref(), Some("versions"));
}

#[test]
fn append_sanitizes_embedded_newlines() {
    let file =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-history-newlines/history");
    let _ = fs::remove_dir_all(file.parent().unwrap());

    history::append(&file, "first\r\nsecond\nthird").unwrap();

    let contents = fs::read_to_string(&file).unwrap();
    assert_eq!(contents, "first second third\n");
}

#[test]
fn append_compacts_history_when_it_exceeds_twice_max_entries() {
    let file =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-history-compact/history");
    let _ = fs::remove_dir_all(file.parent().unwrap());
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let total = 2 * MAX_ENTRIES;
    let initial: String = (0..total).map(|index| format!("cmd {index}\n")).collect();
    fs::write(&file, initial).unwrap();

    history::append(&file, "latest").unwrap();

    let contents = fs::read_to_string(&file).unwrap();
    let lines: Vec<&str> = contents.lines().collect();
    assert_eq!(lines.len(), MAX_ENTRIES);
    assert_eq!(lines.last().copied(), Some("latest"));
    assert_eq!(lines.first().copied(), Some("cmd 1001"));
}
