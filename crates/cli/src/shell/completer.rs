use kiri_command::{CommandManager, Completion};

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
