use std::{
    io, panic,
    sync::{
        Once,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use crossterm::{
    event::{
        self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyCode, KeyEvent, KeyEventKind,
        KeyModifiers,
    },
    execute, terminal,
};

const DEFAULT_SIZE: (u16, u16) = (80, 24);
static RAW_MODE_ACTIVE: AtomicBool = AtomicBool::new(false);
static PANIC_HOOK_INSTALLED: Once = Once::new();

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Enter,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    Escape,
    WordLeft,
    WordRight,
    DeleteWordBackward,
    DeleteWordForward,
    KillToStart,
    KillToEnd,
    Interrupt,
    EndOfInput,
    ClearScreen,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    Key(Key),
    Char(char),
    Paste(String),
    Resize,
}

pub struct RawGuard;

impl RawGuard {
    pub fn enter() -> io::Result<Self> {
        PANIC_HOOK_INSTALLED.call_once(|| {
            let previous = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                restore();
                previous(info);
            }));
        });
        terminal::enable_raw_mode()?;
        execute!(io::stdout(), EnableBracketedPaste)?;
        RAW_MODE_ACTIVE.store(true, Ordering::Release);
        Ok(Self)
    }
}

impl Drop for RawGuard {
    fn drop(&mut self) {
        restore();
    }
}

pub fn restore() {
    if RAW_MODE_ACTIVE.swap(false, Ordering::AcqRel) {
        let _ = execute!(io::stdout(), DisableBracketedPaste);
        let _ = terminal::disable_raw_mode();
    }
}

pub fn read_input() -> io::Result<Input> {
    loop {
        if let Some(input) = normalize(event::read()?) {
            return Ok(input);
        }
    }
}

pub fn poll_input(patience: Duration) -> io::Result<Option<Input>> {
    if event::poll(patience)? {
        event::read().map(normalize)
    } else {
        Ok(None)
    }
}

pub fn size() -> (usize, usize) {
    let (columns, rows) = terminal::size().unwrap_or(DEFAULT_SIZE);
    (usize::from(columns), usize::from(rows))
}

pub fn normalize(event: Event) -> Option<Input> {
    match event {
        Event::Key(key) if key.kind != KeyEventKind::Release => normalize_key(key),
        Event::Paste(text) => Some(Input::Paste(text)),
        Event::Resize(..) => Some(Input::Resize),
        _ => None,
    }
}

fn normalize_key(key: KeyEvent) -> Option<Input> {
    let control = key.modifiers.contains(KeyModifiers::CONTROL);
    let word = control || key.modifiers.contains(KeyModifiers::ALT);
    let named = match key.code {
        KeyCode::Char(character) if control => return control_key(character),
        KeyCode::Char(_) if key.modifiers.contains(KeyModifiers::ALT) => return None,
        KeyCode::Char(character) => return Some(Input::Char(character)),
        KeyCode::Enter => Key::Enter,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::Backspace if word => Key::DeleteWordBackward,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Delete if word => Key::DeleteWordForward,
        KeyCode::Delete => Key::Delete,
        KeyCode::Left if word => Key::WordLeft,
        KeyCode::Left => Key::Left,
        KeyCode::Right if word => Key::WordRight,
        KeyCode::Right => Key::Right,
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Home => Key::Home,
        KeyCode::End => Key::End,
        KeyCode::Esc => Key::Escape,
        _ => return None,
    };
    Some(Input::Key(named))
}

fn control_key(character: char) -> Option<Input> {
    let key = match character.to_ascii_lowercase() {
        'c' => Key::Interrupt,
        'd' => Key::EndOfInput,
        'a' => Key::Home,
        'e' => Key::End,
        'u' => Key::KillToStart,
        'k' => Key::KillToEnd,
        'w' => Key::DeleteWordBackward,
        'l' => Key::ClearScreen,
        'h' => Key::Backspace,
        _ => return None,
    };
    Some(Input::Key(key))
}
