use std::mem;

use crate::{
    console::answer,
    console::commands::{ConsoleAction, ConsoleCommands},
    shell::history::History,
    shell::line_reader::{LineReader, Outcome},
    shell::terminal::Input,
    theme::Theme,
    theme::ansi::CLEAR_SCREEN,
    ui::format,
};

const QUIT: &str = "quit";

#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    Send(String),
    Stop,
}

pub struct ConsoleView<'a> {
    commands: &'a ConsoleCommands,
    theme: &'a Theme,
    reader: LineReader<'a, &'a ConsoleCommands>,
    size: (usize, usize),
    output: String,
}

impl<'a> ConsoleView<'a> {
    pub fn new(
        commands: &'a ConsoleCommands,
        prompt: &'a str,
        history: &'a mut History,
        theme: &'a Theme,
        size: (usize, usize),
    ) -> Self {
        Self {
            commands,
            theme,
            reader: LineReader::new(commands, prompt, history, theme),
            size,
            output: String::new(),
        }
    }

    pub fn resize(&mut self, size: (usize, usize)) {
        self.size = size;
    }

    pub fn print(&mut self, text: &str) {
        self.output.push_str(&self.reader.erase(self.size.0));
        for line in text.lines() {
            self.output.push_str(line);
            self.output.push_str("\r\n");
        }
    }

    pub fn answer(&mut self, line: &str) {
        if let Some(answer) = answer::describe(line, &self.theme.style(true)) {
            self.print(&answer);
        }
    }

    pub fn handle(&mut self, input: Input) -> Option<Request> {
        match self.reader.handle(input) {
            Outcome::Pending => None,
            Outcome::ClearScreen => {
                self.clear();
                None
            }
            Outcome::Interrupted if self.reader.is_empty() => Some(Request::Stop),
            Outcome::Interrupted => {
                self.finish_line();
                None
            }
            Outcome::EndOfInput => Some(Request::Send(QUIT.to_owned())),
            Outcome::Submitted(line) => {
                self.finish_line();
                self.submit(line.trim())
            }
        }
    }

    /// Takes the output since the last call and paints the prompt below it.
    pub fn paint(&mut self) -> String {
        let prompt = self.reader.paint(self.size);
        self.output.push_str(&prompt);
        mem::take(&mut self.output)
    }

    /// Like `paint`, but without a prompt.
    pub fn close(mut self) -> String {
        self.output.push_str(&self.reader.erase(self.size.0));
        self.output
    }

    fn submit(&mut self, line: &str) -> Option<Request> {
        if line.is_empty() {
            return None;
        }

        self.reader.remember(line);
        match self.commands.parse(line) {
            Ok(ConsoleAction::Send) => return Some(Request::Send(line.to_owned())),
            Ok(ConsoleAction::Help(page)) => self.print(&format::help(&page, self.theme, true)),
            Ok(ConsoleAction::Clear) => self.clear(),
            Err(message) => self.print(&format::error_line(&message, self.theme, true)),
        }

        None
    }

    fn finish_line(&mut self) {
        let settled = self.reader.settle(self.size.0);
        self.output.push_str(&settled);
        self.reader.start_over();
    }

    fn clear(&mut self) {
        self.output.push_str(CLEAR_SCREEN);
        self.reader.forget_painted();
    }
}
