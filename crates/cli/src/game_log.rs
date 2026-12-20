use crate::theme::{Style, Theme};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameLevel {
    Error,
    Warn,
    Info,
    Debug,
}

pub struct GameLogFormatter<'a> {
    theme: &'a Theme,
    colored: bool,
    is_stderr: bool,
    last_level: Option<GameLevel>,
}

struct Header<'a> {
    time: &'a str,
    thread: &'a str,
    level_text: &'a str,
    level: GameLevel,
    source: Option<(&'a str, &'a str, &'a str)>,
    has_colon: bool,
    rest: &'a str,
}

impl<'a> GameLogFormatter<'a> {
    pub fn new(theme: &'a Theme, colored: bool, is_stderr: bool) -> Self {
        Self {
            theme,
            colored,
            is_stderr,
            last_level: None,
        }
    }

    pub fn format_line(&mut self, line: &str) -> String {
        let (body, ending) = split_line_ending(line);
        if !self.colored || body.is_empty() || body.contains("\x1b[") {
            return line.to_owned();
        }

        let style = self.theme.style(true);
        if let Some(header) = parse_header(body) {
            self.last_level = Some(header.level);
            let mut output = format_header(&header, &style);
            output.push_str(ending);
            return output;
        }

        let styled = match self.last_level {
            Some(level) => paint_message(level, body, &style),
            None if self.is_stderr => style.error(body),
            None => style.text(body),
        };
        format!("{styled}{ending}")
    }
}

fn split_line_ending(line: &str) -> (&str, &str) {
    if let Some(body) = line.strip_suffix("\r\n") {
        (body, "\r\n")
    } else if let Some(body) = line.strip_suffix('\n') {
        (body, "\n")
    } else {
        (line, "")
    }
}

fn parse_header(body: &str) -> Option<Header<'_>> {
    let after_open = body.strip_prefix('[')?;
    let time_end = after_open.find(']')?;
    let time = &after_open[..time_end];
    if time.is_empty() || time.contains('[') {
        return None;
    }

    let after_time = after_open[time_end + 1..].strip_prefix(" [")?;
    let meta_end = after_time.find(']')?;
    let meta = &after_time[..meta_end];
    let (thread, level_text) = meta.rsplit_once('/')?;
    let level = parse_level(level_text)?;
    let mut rest = &after_time[meta_end + 1..];

    let source = parse_source(rest).map(|(open, text, close, remaining)| {
        rest = remaining;
        (open, text, close)
    });

    let has_colon = if let Some(after_colon) = rest.strip_prefix(':') {
        rest = after_colon;
        true
    } else if rest.is_empty() || rest.starts_with(' ') {
        false
    } else {
        return None;
    };

    Some(Header {
        time,
        thread,
        level_text,
        level,
        source,
        has_colon,
        rest,
    })
}

fn parse_source(input: &str) -> Option<(&str, &str, &str, &str)> {
    if let Some(after_open) = input.strip_prefix(" [") {
        let end = after_open.find(']')?;
        let text = &after_open[..end];
        return Some((" [", text, "]", &after_open[end + 1..]));
    }

    if let Some(after_open) = input.strip_prefix(" (") {
        let end = after_open.find(')')?;
        let text = &after_open[..end];
        return Some((" (", text, ")", &after_open[end + 1..]));
    }

    None
}

fn parse_level(text: &str) -> Option<GameLevel> {
    match text.to_ascii_uppercase().as_str() {
        "ERROR" | "FATAL" | "SEVERE" => Some(GameLevel::Error),
        "WARN" | "WARNING" => Some(GameLevel::Warn),
        "INFO" => Some(GameLevel::Info),
        "DEBUG" | "TRACE" | "FINE" | "FINER" | "FINEST" => Some(GameLevel::Debug),
        _ => None,
    }
}

fn format_header(header: &Header<'_>, style: &Style<'_>) -> String {
    let time = format!("[{}]", header.time);
    let level_text = paint_level(header.level, header.level_text, style);
    let mut output = format!(
        "{} {}{}{}{}{}",
        style.muted(&time),
        style.muted("["),
        style.service(header.thread),
        style.muted("/"),
        level_text,
        style.muted("]"),
    );

    if let Some((open, text, close)) = header.source {
        output.push_str(&style.muted(open));
        output.push_str(&style.service(text));
        output.push_str(&style.muted(close));
    }

    if header.has_colon {
        output.push_str(&style.muted(":"));
    }

    let message_start = header
        .rest
        .find(|ch| ch != ' ')
        .unwrap_or(header.rest.len());
    let (spaces, message) = header.rest.split_at(message_start);
    output.push_str(spaces);
    if !message.is_empty() {
        output.push_str(&paint_message(header.level, message, style));
    }

    output
}

fn paint_level(level: GameLevel, text: &str, style: &Style<'_>) -> String {
    match level {
        GameLevel::Error => style.error(text),
        GameLevel::Warn => style.warning(text),
        GameLevel::Info => style.info(text),
        GameLevel::Debug => style.muted(text),
    }
}

fn paint_message(level: GameLevel, text: &str, style: &Style<'_>) -> String {
    match level {
        GameLevel::Error => style.error(text),
        GameLevel::Warn => style.warning(text),
        GameLevel::Info => style.text(text),
        GameLevel::Debug => style.muted(text),
    }
}
