use kiri_command::{Completion, quote};

use crate::{
    shell::cells,
    shell::completer::Completer,
    shell::editor::Editor,
    shell::history::{self, Direction, History},
    shell::menu::{self, Menu},
    shell::popup,
    shell::terminal::{Input, Key},
    theme::Theme,
    theme::paint::{self, Frame, Painted},
};

const QUOTES: [char; 2] = ['"', '\''];

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Pending,
    Submitted(String),
    Interrupted,
    EndOfInput,
    ClearScreen,
}

pub struct LineReader<'a, C> {
    completer: C,
    prompt: &'a str,
    history: &'a mut History,
    theme: &'a Theme,
    editor: Editor,
    menu: Option<Menu>,
    menu_seen: (u32, usize),
    painted: Painted,
}

impl<'a, C: Completer> LineReader<'a, C> {
    pub fn new(completer: C, prompt: &'a str, history: &'a mut History, theme: &'a Theme) -> Self {
        history.reset();
        Self {
            completer,
            prompt,
            history,
            theme,
            editor: Editor::default(),
            menu: None,
            menu_seen: (0, 0),
            painted: Painted::default(),
        }
    }

    pub fn handle(&mut self, input: Input) -> Outcome {
        match input {
            Input::Char(character) => self.editor.insert_char(character),
            Input::Paste(text) => self.editor.insert_str(&text.replace(['\r', '\n'], " ")),
            Input::Resize => {}
            Input::Key(key) => {
                if let Some(outcome) = self.handle_key(key) {
                    return outcome;
                }
            }
        }

        self.refresh_menu();
        Outcome::Pending
    }

    pub fn paint(&mut self, (columns, rows): (usize, usize)) -> String {
        let text = self.editor.text();
        let completion = self.suggest();
        let hint = hint(&self.menu, &self.editor, self.history);
        let used_rows = (cells::width(self.prompt) + cells::width(text) + cells::width(hint))
            / columns.max(1)
            + 1;
        let free_rows = rows.saturating_sub(used_rows + 1);
        let popup = match &mut self.menu {
            Some(menu) => menu.lines(columns, free_rows.min(menu::MAX_ROWS), self.theme),
            None if text.is_empty() || free_rows == 0 => Vec::new(),
            None => popup::live_lines(
                &completion,
                &text[completion.start.min(self.editor.cursor())..self.editor.cursor()],
                columns,
                free_rows.min(popup::MAX_ROWS),
                self.theme,
            ),
        };
        let frame = self.frame(columns, &completion, hint, &popup);
        let mut painted = self.painted;
        let output = paint::paint(&frame, &mut painted);
        self.painted = painted;
        output
    }

    pub fn settle(&mut self, columns: usize) -> String {
        let completion = self.suggest();
        let frame = self.frame(columns, &completion, "", &[]);
        let mut painted = self.painted;
        let output = paint::settle(&frame, &mut painted);
        self.painted = painted;
        output
    }

    pub fn erase(&mut self, columns: usize) -> String {
        paint::erase(columns, &mut self.painted)
    }

    pub fn forget_painted(&mut self) {
        self.painted = Painted::default();
    }

    pub fn is_empty(&self) -> bool {
        self.editor.text().is_empty()
    }

    pub fn remember(&mut self, line: &str) {
        self.history.add(line);
    }

    pub fn start_over(&mut self) {
        self.editor.clear();
        self.menu = None;
        self.history.reset();
    }

    fn frame<'f>(
        &'f self,
        columns: usize,
        completion: &Completion,
        hint: &'f str,
        popup: &'f [String],
    ) -> Frame<'f> {
        let text = self.editor.text();
        let matched = self.completer.matched(text);
        let is_rejected = matched < text.trim_end().len()
            && completion.items.is_empty()
            && completion.expected.is_empty();
        Frame {
            prompt: self.prompt,
            text,
            cursor: self.editor.cursor(),
            matched,
            is_rejected,
            hint,
            popup,
            width: columns,
            theme: self.theme,
        }
    }

    fn handle_key(&mut self, key: Key) -> Option<Outcome> {
        match key {
            Key::Enter => return self.enter(),
            Key::Interrupt => return Some(Outcome::Interrupted),
            Key::EndOfInput if self.is_empty() => return Some(Outcome::EndOfInput),
            Key::ClearScreen => return Some(Outcome::ClearScreen),
            Key::Tab => self.tab(),
            Key::BackTab => self.navigate_menu(Menu::previous),
            Key::Escape => self.menu = None,
            Key::Up => self.vertical(Menu::up, Direction::Older),
            Key::Down => self.vertical(Menu::down, Direction::Newer),
            Key::Left if self.menu.is_some() => self.navigate_menu(Menu::previous),
            Key::Right if self.menu.is_some() => self.navigate_menu(Menu::next),
            Key::Right if self.accept_hint(|hint| hint) => {}
            Key::WordRight if self.accept_hint(history::first_word) => {}
            Key::Left => self.editor.move_left(),
            Key::Right => self.editor.move_right(),
            Key::WordLeft => self.editor.move_word_left(),
            Key::WordRight => self.editor.move_word_right(),
            Key::Home => self.editor.move_home(),
            Key::End => self.editor.move_end(),
            Key::Backspace => self.editor.backspace(),
            Key::Delete | Key::EndOfInput => self.editor.delete(),
            Key::DeleteWordBackward => self.editor.delete_word_backward(),
            Key::DeleteWordForward => self.editor.delete_word_forward(),
            Key::KillToStart => self.editor.kill_to_start(),
            Key::KillToEnd => self.editor.kill_to_end(),
        }

        None
    }

    fn enter(&mut self) -> Option<Outcome> {
        let Some(menu) = self.menu.take() else {
            return Some(Outcome::Submitted(self.editor.text().to_owned()));
        };

        self.complete_with(menu.start(), menu.selected_text());
        None
    }

    fn tab(&mut self) {
        if let Some(menu) = &mut self.menu {
            menu.next();
            return;
        }

        let completion = self.suggest();
        match completion.items.as_slice() {
            [] => {}
            [only] => self.complete_with(completion.start, &only.text),
            _ => {
                let menu = Menu::new(completion);
                self.extend_to_common_prefix(&menu);
                self.menu_seen = self.edit_position();
                self.menu = Some(menu);
            }
        }
    }

    fn vertical(&mut self, navigate: fn(&mut Menu), direction: Direction) {
        if self.menu.is_some() {
            self.navigate_menu(navigate);
            return;
        }

        let found = self.history.search(
            direction,
            self.editor.text(),
            self.editor.cursor(),
            self.editor.revision(),
        );
        if let Some(text) = found {
            self.editor.set_text(&text);
            self.history.browsed(self.editor.revision());
        }
    }

    fn navigate_menu(&mut self, navigate: fn(&mut Menu)) {
        if let Some(menu) = &mut self.menu {
            navigate(menu);
        }
    }

    fn accept_hint(&mut self, part: fn(&str) -> &str) -> bool {
        if self.menu.is_some() || !self.editor.is_at_end() {
            return false;
        }

        let Some(hint) = self
            .history
            .hint(self.editor.text(), self.editor.revision())
        else {
            return false;
        };

        self.editor.insert_str(part(hint));
        true
    }

    fn complete_with(&mut self, start: usize, text: &str) {
        let mut replacement = quote(text);
        if self.editor.is_at_end() && !text.ends_with('/') {
            replacement.push(' ');
        }

        self.editor.replace_until_cursor(start, &replacement);
    }

    fn extend_to_common_prefix(&mut self, menu: &Menu) {
        let prefix = menu.common_prefix();
        let typed =
            self.editor.text()[menu.start()..self.editor.cursor()].trim_start_matches(QUOTES);
        if cells::width(prefix) > cells::width(typed) && !prefix.contains(char::is_whitespace) {
            self.editor
                .replace_until_cursor(menu.start(), &quote(prefix));
        }
    }

    fn refresh_menu(&mut self) {
        if self.menu.is_none() || self.edit_position() == self.menu_seen {
            return;
        }

        self.menu_seen = self.edit_position();
        let completion = self.suggest();
        self.menu = (!self.editor.text().is_empty() && !completion.items.is_empty())
            .then(|| Menu::new(completion));
    }

    fn edit_position(&self) -> (u32, usize) {
        (self.editor.revision(), self.editor.cursor())
    }

    fn suggest(&self) -> Completion {
        self.completer
            .suggest(self.editor.text(), self.editor.cursor())
    }
}

fn hint<'h>(menu: &Option<Menu>, editor: &'h Editor, history: &'h History) -> &'h str {
    if menu.is_some() || !editor.is_at_end() {
        return "";
    }

    history.hint(editor.text(), editor.revision()).unwrap_or("")
}
