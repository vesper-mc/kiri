mod argument;
mod command;
mod help;
mod manager;
mod reader;
mod suggestion;

pub use argument::{Argument, Greedy, Many, U32, Word};
pub use command::{Command, Context};
pub use help::{HelpEntry, HelpPage};
pub use manager::{CommandManager, HELP_FLAGS, help_target};
pub use reader::{Reader, UnterminatedQuote, quote, quote_argv};
pub use suggestion::{Completion, ExpectedArg, Suggestion};
