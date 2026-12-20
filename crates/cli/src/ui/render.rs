use std::borrow::Cow;

use kiri_core::launch::LaunchCommand;

use crate::theme::Theme;

const REDACTED: &str = "<hidden>";

pub fn render(command: &LaunchCommand) -> String {
    render_redacted(command, None)
}

pub fn render_redacted(command: &LaunchCommand, secret: Option<&str>) -> String {
    let token = secret.filter(|token| !token.is_empty());
    command
        .env
        .iter()
        .map(|(key, value)| Cow::Owned(format!("{key}={}", quote(redact(value, token)))))
        .chain(std::iter::once(quote(command.executable.to_string_lossy())))
        .chain(
            command
                .arguments
                .iter()
                .map(|argument| quote(redact(argument, token))),
        )
        .collect::<Vec<_>>()
        .join(" ")
}

fn redact<'a>(value: &'a str, token: Option<&str>) -> Cow<'a, str> {
    match token {
        Some(token) if value.contains(token) => Cow::Owned(value.replace(token, REDACTED)),
        _ => Cow::Borrowed(value),
    }
}

pub fn render_styled(command: &LaunchCommand, theme: &Theme, colored: bool) -> String {
    if !colored {
        return render(command);
    }

    let style = theme.style(true);
    command
        .env
        .iter()
        .map(|(key, value)| style.service(&format!("{key}={}", quote(Cow::Borrowed(value)))))
        .chain(std::iter::once(
            style.accent(&quote(command.executable.to_string_lossy())),
        ))
        .chain(
            command
                .arguments
                .iter()
                .map(|argument| style.text(&quote(Cow::Borrowed(argument)))),
        )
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
