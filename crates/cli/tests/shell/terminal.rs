use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use kiri_cli::shell::terminal::{Input, Key, normalize};

fn press(code: KeyCode, modifiers: KeyModifiers) -> Option<Input> {
    normalize(Event::Key(KeyEvent::new(code, modifiers)))
}

fn plain(code: KeyCode) -> Option<Input> {
    press(code, KeyModifiers::NONE)
}

fn key(key: Key) -> Option<Input> {
    Some(Input::Key(key))
}

#[test]
fn characters_are_typed() {
    assert_eq!(plain(KeyCode::Char('a')), Some(Input::Char('a')));
    assert_eq!(
        press(KeyCode::Char('A'), KeyModifiers::SHIFT),
        Some(Input::Char('A'))
    );
}

#[test]
fn named_keys_map_to_their_meaning() {
    assert_eq!(plain(KeyCode::Enter), key(Key::Enter));
    assert_eq!(plain(KeyCode::Tab), key(Key::Tab));
    assert_eq!(plain(KeyCode::BackTab), key(Key::BackTab));
    assert_eq!(plain(KeyCode::Backspace), key(Key::Backspace));
    assert_eq!(plain(KeyCode::Delete), key(Key::Delete));
    assert_eq!(plain(KeyCode::Esc), key(Key::Escape));
    assert_eq!(plain(KeyCode::Home), key(Key::Home));
    assert_eq!(plain(KeyCode::End), key(Key::End));
    assert_eq!(plain(KeyCode::Up), key(Key::Up));
    assert_eq!(plain(KeyCode::Down), key(Key::Down));
    assert_eq!(plain(KeyCode::Left), key(Key::Left));
    assert_eq!(plain(KeyCode::Right), key(Key::Right));
}

#[test]
fn control_or_alt_turn_arrows_and_deletes_into_word_moves() {
    assert_eq!(
        press(KeyCode::Left, KeyModifiers::CONTROL),
        key(Key::WordLeft)
    );
    assert_eq!(
        press(KeyCode::Right, KeyModifiers::ALT),
        key(Key::WordRight)
    );
    assert_eq!(
        press(KeyCode::Backspace, KeyModifiers::CONTROL),
        key(Key::DeleteWordBackward)
    );
    assert_eq!(
        press(KeyCode::Delete, KeyModifiers::CONTROL),
        key(Key::DeleteWordForward)
    );
}

#[test]
fn control_letters_are_editing_commands() {
    let control = |letter| press(KeyCode::Char(letter), KeyModifiers::CONTROL);

    assert_eq!(control('c'), key(Key::Interrupt));
    assert_eq!(control('d'), key(Key::EndOfInput));
    assert_eq!(control('a'), key(Key::Home));
    assert_eq!(control('e'), key(Key::End));
    assert_eq!(control('u'), key(Key::KillToStart));
    assert_eq!(control('k'), key(Key::KillToEnd));
    assert_eq!(control('w'), key(Key::DeleteWordBackward));
    assert_eq!(control('l'), key(Key::ClearScreen));
    assert_eq!(control('h'), key(Key::Backspace));
    assert_eq!(control('z'), None);
}

#[test]
fn alt_letters_are_ignored() {
    assert_eq!(press(KeyCode::Char('b'), KeyModifiers::ALT), None);
}

#[test]
fn key_releases_are_ignored() {
    let mut release = KeyEvent::new(KeyCode::Char('a'), KeyModifiers::NONE);
    release.kind = KeyEventKind::Release;

    assert_eq!(normalize(Event::Key(release)), None);
}

#[test]
fn pastes_and_resizes_are_passed_on() {
    assert_eq!(
        normalize(Event::Paste("run 1.20".to_owned())),
        Some(Input::Paste("run 1.20".to_owned()))
    );
    assert_eq!(normalize(Event::Resize(80, 24)), Some(Input::Resize));
}

#[test]
fn other_events_are_ignored() {
    assert_eq!(normalize(Event::FocusGained), None);
}
