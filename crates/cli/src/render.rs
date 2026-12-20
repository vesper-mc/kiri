use std::borrow::Cow;

use kiri_core::launch::LaunchCommand;

const REDACTED: &str = "<hidden>";

/// One line a POSIX shell would run as the same command.
pub fn render(command: &LaunchCommand) -> String {
    render_redacted(command, None)
}

pub fn render_redacted(command: &LaunchCommand, secret: Option<&str>) -> String {
    let token = secret.filter(|token| !token.is_empty());
    std::iter::once(command.executable.to_string_lossy())
        .chain(command.arguments.iter().map(|argument| match token {
            Some(token) if argument.contains(token) => {
                Cow::Owned(argument.replace(token, REDACTED))
            }
            _ => Cow::from(argument),
        }))
        .map(quote)
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote(argument: Cow<str>) -> Cow<str> {
    let is_plain = !argument.is_empty()
        && argument
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_@%+=:,./-".contains(c));
    if is_plain {
        argument
    } else {
        Cow::Owned(format!("'{}'", argument.replace('\'', "'\\''")))
    }
}
