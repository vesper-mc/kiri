use kiri_cli::{
    console::commands::{ConsoleCommands, InstanceFiles},
    console::view::{ConsoleView, Request},
    shell::history::History,
    shell::terminal::{Input, Key},
    theme::Theme,
    theme::ansi::CLEAR_SCREEN,
};
use kiri_core::{instance::Instance, paths::Paths};

const SIZE: (usize, usize) = (80, 24);
const PROMPT: &str = "main> ";

fn with_view(check: impl FnOnce(&mut ConsoleView)) {
    let files = InstanceFiles::new(&Paths::new("/nowhere"), &Instance::new("main", "26.4"));
    let commands = ConsoleCommands::new(files);
    let mut history = History::default();
    let theme = Theme::default();
    check(&mut ConsoleView::new(
        &commands,
        PROMPT,
        &mut history,
        &theme,
        SIZE,
    ));
}

fn type_text(view: &mut ConsoleView, text: &str) {
    for character in text.chars() {
        assert_eq!(view.handle(Input::Char(character)), None);
    }
}

fn press(view: &mut ConsoleView, key: Key) -> Option<Request> {
    view.handle(Input::Key(key))
}

fn submit(view: &mut ConsoleView, line: &str) -> Option<Request> {
    type_text(view, line);
    press(view, Key::Enter)
}

fn sent(line: &str) -> Option<Request> {
    Some(Request::Send(line.to_owned()))
}

#[test]
fn a_line_is_sent_without_the_spaces_around_it() {
    with_view(|view| {
        assert_eq!(submit(view, " tap jump; state "), sent("tap jump; state"));
        assert_eq!(submit(view, "state"), sent("state"));
        assert_eq!(submit(view, "  "), None);
    });
}

#[test]
fn printed_text_replaces_the_prompt_which_comes_back_below() {
    with_view(|view| {
        type_text(view, "sta");
        view.paint();

        view.print("one\ntwo\n");
        let output = view.paint();

        assert!(output.starts_with("\r\x1b[Jone\r\ntwo\r\n"), "{output:?}");
        let prompt = output.rfind(PROMPT).unwrap();
        assert!(output[prompt..].contains("sta"));
    });
}

#[test]
fn printing_moves_up_to_the_start_of_a_wrapped_line() {
    with_view(|view| {
        type_text(view, &format!("chat {}", "a".repeat(100)));
        view.paint();

        view.print("log");

        assert!(view.paint().starts_with("\r\x1b[1A\x1b[Jlog\r\n"));
    });
}

#[test]
fn answers_are_shown_and_chat_is_not() {
    with_view(|view| {
        view.answer(r#"{"id":1,"ok":false,"tick":1,"error":"not in a world"}"#);
        view.answer(r#"{"event":"chat","tick":1,"text":"hello"}"#);

        let output = view.paint();

        assert!(output.contains("not in a world"));
        assert!(!output.contains("hello"));
    });
}

#[test]
fn ctrl_c_drops_a_typed_line_and_stops_the_game_on_an_empty_one() {
    with_view(|view| {
        type_text(view, "stat");

        assert_eq!(press(view, Key::Interrupt), None);
        assert_eq!(press(view, Key::Interrupt), Some(Request::Stop));
    });
}

#[test]
fn ctrl_d_quits_the_game() {
    with_view(|view| assert_eq!(press(view, Key::EndOfInput), sent("quit")));
}

#[test]
fn sent_lines_can_be_recalled() {
    with_view(|view| {
        submit(view, "state");
        press(view, Key::Up);

        assert_eq!(press(view, Key::Enter), sent("state"));
    });
}

#[test]
fn help_is_shown_instead_of_sent() {
    with_view(|view| {
        assert_eq!(submit(view, "help"), None);

        let output = view.paint();

        assert!(output.contains("respawn"));
        assert!(!output.replace("\r\n", "").contains('\n'));
    });
}

#[test]
fn help_for_an_unknown_command_is_an_error() {
    with_view(|view| {
        assert_eq!(submit(view, "help fly"), None);
        assert!(view.paint().contains("Unknown command"));
    });
}

#[test]
fn clear_and_ctrl_l_clear_the_screen() {
    with_view(|view| {
        assert_eq!(submit(view, "clear"), None);
        assert!(view.paint().contains(CLEAR_SCREEN));
        assert_eq!(press(view, Key::ClearScreen), None);
        assert!(view.paint().contains(CLEAR_SCREEN));
    });
}

#[test]
fn a_new_size_changes_where_the_prompt_starts() {
    with_view(|view| {
        type_text(view, &"a".repeat(60));
        view.paint();
        view.resize((40, 24));

        view.print("log");

        assert!(view.paint().starts_with("\r\x1b[1A\x1b[Jlog\r\n"));
    });
}

#[test]
fn closing_removes_the_prompt_and_keeps_what_was_printed() {
    let files = InstanceFiles::new(&Paths::new("/nowhere"), &Instance::new("main", "26.4"));
    let commands = ConsoleCommands::new(files);
    let mut history = History::default();
    let theme = Theme::default();
    let mut view = ConsoleView::new(&commands, PROMPT, &mut history, &theme, SIZE);
    view.paint();
    view.print("last words");

    assert_eq!(view.close(), "\r\x1b[Jlast words\r\n");
}
