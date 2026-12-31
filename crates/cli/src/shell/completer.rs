use kiri_command::{CommandManager, Completion, Reader, Suggestion};

use crate::command::{JSON_FLAG, mask_json_flags};

const JSON_DESCRIPTION: &str = "Output as JSON";

pub trait Completer {
    fn suggest(&self, text: &str, cursor: usize) -> Completion;

    fn matched(&self, text: &str) -> usize;
}

impl<C: Completer> Completer for &C {
    fn suggest(&self, text: &str, cursor: usize) -> Completion {
        (**self).suggest(text, cursor)
    }

    fn matched(&self, text: &str) -> usize {
        (**self).matched(text)
    }
}

pub struct CommandCompleter<'a, S, O> {
    commands: &'a CommandManager<S, O>,
    source: &'a S,
}

impl<'a, S, O> CommandCompleter<'a, S, O> {
    pub fn new(commands: &'a CommandManager<S, O>, source: &'a S) -> Self {
        Self { commands, source }
    }
}

impl<S, O> Completer for CommandCompleter<'_, S, O> {
    fn suggest(&self, text: &str, cursor: usize) -> Completion {
        self.commands.suggest(self.source, text, cursor)
    }

    fn matched(&self, text: &str) -> usize {
        self.commands.matched(self.source, text)
    }
}

pub struct ShellCompleter<'a, S, O>(CommandCompleter<'a, S, O>);

impl<'a, S, O> ShellCompleter<'a, S, O> {
    pub fn new(commands: &'a CommandManager<S, O>, source: &'a S) -> Self {
        Self(CommandCompleter::new(commands, source))
    }
}

impl<S, O> Completer for ShellCompleter<'_, S, O> {
    fn suggest(&self, text: &str, cursor: usize) -> Completion {
        let typed = &text[..cursor];
        let partial_start = partial_token_start(typed);
        let (has_json, masked_prefix) = mask_json_flags(&typed[..partial_start]);
        let masked_typed = format!("{masked_prefix}{}", &typed[partial_start..]);
        let mut completion = self.0.suggest(&masked_typed, cursor);
        let partial_word = &typed[completion.start..cursor];
        if !has_json
            && partial_word.starts_with('-')
            && JSON_FLAG.starts_with(&partial_word.to_ascii_lowercase())
            && !completion.items.iter().any(|item| item.text == JSON_FLAG)
        {
            completion
                .items
                .push(Suggestion::described(JSON_FLAG, JSON_DESCRIPTION));
            completion.items.sort_by(|a, b| {
                a.text
                    .to_lowercase()
                    .cmp(&b.text.to_lowercase())
                    .then_with(|| a.text.cmp(&b.text))
            });
            completion.items.dedup_by(|a, b| a.text == b.text);
        }

        completion
    }

    fn matched(&self, text: &str) -> usize {
        let (has_json, masked) = mask_json_flags(text);
        if !has_json {
            return self.0.matched(text);
        }

        let mut matched = self.0.matched(&masked);
        loop {
            let mut reader = Reader::at(text, matched);
            reader.skip_whitespace();
            let start = reader.cursor();
            if reader.is_at_end() || reader.read_token().is_err() {
                break;
            }

            let end = reader.cursor();
            if &text[start..end] == JSON_FLAG {
                matched = end;
            } else {
                break;
            }
        }

        matched
    }
}

fn partial_token_start(typed: &str) -> usize {
    let mut reader = Reader::new(typed);
    loop {
        reader.skip_whitespace();
        let start = reader.cursor();
        if reader.is_at_end() || reader.read_token().is_err() || reader.is_at_end() {
            return start;
        }
    }
}
