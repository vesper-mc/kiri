use kiri_cli::{
    command::candidates::Candidates,
    command::{self, Commands},
    shell::PROMPT,
    shell::completer::{CommandCompleter, Completer},
    shell::history::History,
    shell::line_reader::{LineReader, Outcome},
    shell::terminal::{Input, Key},
    theme::Theme,
};
use kiri_core::paths::Paths;

struct Fixture {
    commands: Commands,
    candidates: Candidates,
    history: History,
    theme: Theme,
}

fn fixture() -> Fixture {
    let mut candidates = Candidates::empty(Paths::new("/nowhere"));
    candidates.versions = ["1.20.1", "1.20", "1.19.4"].map(str::to_owned).to_vec();
    Fixture {
        commands: command::build(),
        candidates,
        history: History::default(),
        theme: Theme::default(),
    }
}

fn type_text(reader: &mut LineReader<impl Completer>, text: &str) {
    for character in text.chars() {
        reader.handle(Input::Char(character));
    }
}

fn press(reader: &mut LineReader<impl Completer>, key: Key) -> Outcome {
    reader.handle(Input::Key(key))
}

fn submitted(reader: &mut LineReader<impl Completer>) -> String {
    match press(reader, Key::Enter) {
        Outcome::Submitted(line) => line,
        other => panic!("expected a submitted line, got {other:?}"),
    }
}

#[test]
fn typed_characters_are_submitted_on_enter() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );

    type_text(&mut reader, "versions all");

    assert_eq!(submitted(&mut reader), "versions all");
}

#[test]
fn a_paste_becomes_a_single_line() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );

    reader.handle(Input::Paste("run\n1.20\r\n".to_owned()));

    assert_eq!(submitted(&mut reader), "run 1.20  ");
}

#[test]
fn control_keys_end_the_prompt() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );

    assert_eq!(press(&mut reader, Key::EndOfInput), Outcome::EndOfInput);
    assert_eq!(press(&mut reader, Key::Interrupt), Outcome::Interrupted);
    assert_eq!(press(&mut reader, Key::ClearScreen), Outcome::ClearScreen);
}

#[test]
fn end_of_input_with_text_deletes_a_character_instead() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "ab");
    press(&mut reader, Key::Home);

    assert_eq!(press(&mut reader, Key::EndOfInput), Outcome::Pending);
    assert_eq!(submitted(&mut reader), "b");
}

#[test]
fn start_over_forgets_the_line() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "versions");

    reader.start_over();

    assert_eq!(submitted(&mut reader), "");
}

#[test]
fn tab_with_one_match_completes_it_with_a_trailing_space() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "ver");

    press(&mut reader, Key::Tab);

    assert_eq!(submitted(&mut reader), "versions ");
}

#[test]
fn tab_with_several_matches_completes_the_common_prefix_and_opens_the_menu() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "run 1.2");

    press(&mut reader, Key::Tab);
    let drawn = reader.paint((80, 24));

    assert!(drawn.contains("1.20.1"));
    assert!(drawn.contains("1.20 "));
    assert!(drawn.contains("run 1.20"));
}

#[test]
fn enter_with_an_open_menu_accepts_the_selected_item() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "run 1.2");
    press(&mut reader, Key::Tab);
    press(&mut reader, Key::Tab);

    assert_eq!(press(&mut reader, Key::Enter), Outcome::Pending);

    assert_eq!(submitted(&mut reader), "run 1.20 ");
}

#[test]
fn back_tab_selects_the_previous_item() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "run 1.");
    press(&mut reader, Key::Tab);
    press(&mut reader, Key::BackTab);

    press(&mut reader, Key::Enter);

    assert_eq!(submitted(&mut reader), "run 1.19.4 ");
}

#[test]
fn escape_closes_the_menu_without_completing() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "run 1.");
    press(&mut reader, Key::Tab);

    press(&mut reader, Key::Escape);

    assert_eq!(submitted(&mut reader), "run 1.");
}

#[test]
fn typing_while_the_menu_is_open_narrows_it() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "run 1.");
    press(&mut reader, Key::Tab);
    type_text(&mut reader, "19");
    press(&mut reader, Key::Enter);

    assert_eq!(submitted(&mut reader), "run 1.19.4 ");
}

#[test]
fn a_word_with_spaces_is_quoted_when_accepted() {
    let mut fixture = fixture();
    fixture.candidates.instances = vec![kiri_core::instance::Instance::new("my pack", "1.20.1")];
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "launch my");

    press(&mut reader, Key::Tab);

    assert_eq!(submitted(&mut reader), "launch 'my pack' ");
}

#[test]
fn up_walks_back_through_the_history_and_down_returns_to_the_empty_prompt() {
    let mut fixture = fixture();
    fixture.history.add("versions");
    fixture.history.add("run 1.20");
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );

    press(&mut reader, Key::Up);
    press(&mut reader, Key::Up);
    assert!(reader.paint((80, 24)).contains("versions"));

    press(&mut reader, Key::Down);
    assert!(reader.paint((80, 24)).contains("run 1.20"));
    press(&mut reader, Key::Down);
    assert_eq!(submitted(&mut reader), "");
}

#[test]
fn right_at_the_end_accepts_the_history_hint() {
    let mut fixture = fixture();
    fixture.history.add("versions snapshot");
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "versions");

    press(&mut reader, Key::Right);

    assert_eq!(submitted(&mut reader), "versions snapshot");
}

#[test]
fn word_right_at_the_end_accepts_one_word_of_the_hint() {
    let mut fixture = fixture();
    fixture.history.add("instance edit main memory 4096");
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "instance");

    press(&mut reader, Key::WordRight);

    assert_eq!(submitted(&mut reader), "instance edit");
}

#[test]
fn the_hint_is_drawn_only_with_the_cursor_at_the_end() {
    let mut fixture = fixture();
    fixture.history.add("versions snapshot");
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "versions");
    assert!(reader.paint((80, 24)).contains(" snapshot"));

    press(&mut reader, Key::Left);

    assert!(!reader.paint((80, 24)).contains(" snapshot"));
}

#[test]
fn live_suggestions_appear_below_the_prompt_while_typing() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "in");

    let drawn = reader.paint((80, 24));

    assert!(drawn.contains("\r\n"));
    assert!(drawn.contains("stance"));
}

#[test]
fn an_empty_prompt_shows_no_popup() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );

    assert!(!reader.paint((80, 24)).contains("\r\n"));
}

#[test]
fn a_terminal_without_spare_rows_shows_no_popup() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "in");

    assert!(!reader.paint((80, 2)).contains("\r\n"));
}

#[test]
fn text_that_cannot_be_parsed_is_drawn_in_the_error_color() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "zzz");

    assert!(reader.paint((80, 24)).contains("\x1b[31mzzz"));
}

#[test]
fn text_that_is_still_being_typed_is_not_drawn_in_the_error_color() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "ver");

    assert!(!reader.paint((80, 24)).contains("\x1b[31m"));
}

#[test]
fn settling_ends_with_a_line_break() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "versions");

    assert!(reader.settle(80).ends_with("\r\n"));
}

#[test]
fn word_right_mid_line_moves_cursor_without_accepting_hint_until_at_end() {
    let mut fixture = fixture();
    fixture.history.add("instance edit main memory 4096");
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "instance");
    press(&mut reader, Key::Home);

    press(&mut reader, Key::WordRight);
    assert!(
        reader.paint((80, 24)).contains(" edit"),
        "hint should show once cursor reaches end"
    );

    press(&mut reader, Key::WordRight);
    assert_eq!(submitted(&mut reader), "instance edit");
}

#[test]
fn word_right_with_menu_open_does_not_accept_hidden_hint() {
    let mut fixture = fixture();
    fixture.history.add("run 1.20 extra");
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    type_text(&mut reader, "run 1.2");
    press(&mut reader, Key::Tab);

    press(&mut reader, Key::WordRight);
    press(&mut reader, Key::Escape);

    assert_eq!(submitted(&mut reader), "run 1.20");
}

#[test]
fn completing_a_directory_does_not_append_a_trailing_space() {
    let dir = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("line-reader-dir-tab");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    let mut fixture = fixture();
    fixture.candidates.instances = vec![kiri_core::instance::Instance::new("main", "1.20.1")];
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    let prefix = format!("instance edit main java {}/su", dir.display());
    type_text(&mut reader, &prefix);

    press(&mut reader, Key::Tab);

    assert_eq!(
        submitted(&mut reader),
        format!("instance edit main java {}/sub/", dir.display())
    );
}

#[test]
fn a_remembered_line_can_be_recalled() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        PROMPT,
        &mut fixture.history,
        &fixture.theme,
    );
    assert!(reader.is_empty());

    reader.remember("versions all");
    press(&mut reader, Key::Up);

    assert!(!reader.is_empty());
    assert_eq!(submitted(&mut reader), "versions all");
}

#[test]
fn an_erased_prompt_is_painted_again_from_its_start() {
    let mut fixture = fixture();
    let mut reader = LineReader::new(
        CommandCompleter::new(&fixture.commands, &fixture.candidates),
        "main> ",
        &mut fixture.history,
        &fixture.theme,
    );
    reader.paint((80, 24));

    assert_eq!(reader.erase(80), "\r\x1b[J");
    assert!(reader.paint((80, 24)).starts_with("\r\x1b[Jmain> "));
}
