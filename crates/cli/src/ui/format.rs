use std::fmt::Write;

use kiri_command::{HelpEntry, HelpPage};

use crate::theme::{Style, Theme};

const INDENT: &str = "  ";
const GAP: &str = "  ";
const HERE_MARKER: &str = "<--[HERE]";
const POSITION_MARKER: &str = " at position ";

pub fn help(page: &HelpPage, theme: &Theme, colored: bool) -> String {
    if !colored {
        return page.to_string();
    }

    let style = theme.style(true);
    let mut output = String::new();
    if let Some(unknown) = &page.unknown {
        let _ = writeln!(
            output,
            "{}",
            style.warning(&format!(
                "Unknown \"{unknown}\", showing the help of {}.",
                page.path
            ))
        );
    }

    if !page.path.is_empty() {
        output.push_str(&style.prompt(&page.path));
        if let Some(description) = &page.description {
            let _ = write!(output, "{}{}", style.muted(" - "), style.text(description));
        }
    }

    if !page.aliases.is_empty() {
        write_section(
            &mut output,
            "Aliases:",
            &[page.aliases.join(", ")],
            &style,
            |line, style| style.accent(line),
        );
    }

    write_section(
        &mut output,
        "Usage:",
        &page.usages,
        &style,
        style_usage_line,
    );
    write_entries(&mut output, "Commands:", &page.commands, &style);
    write_entries(&mut output, "Arguments:", &page.arguments, &style);
    write_section(
        &mut output,
        "Examples:",
        &page.examples,
        &style,
        |line, style| style.text(line),
    );
    if let Some(footer) = &page.footer {
        let _ = write!(output, "\n\n{}", style.muted(footer));
    }

    if page.path.is_empty() {
        output.trim_start_matches('\n').to_owned()
    } else {
        output
    }
}

fn write_section(
    output: &mut String,
    title: &str,
    lines: &[String],
    style: &Style<'_>,
    render_line: impl Fn(&str, &Style<'_>) -> String,
) {
    if lines.is_empty() {
        return;
    }

    let _ = write!(output, "\n{}", style.prompt(title));
    for line in lines {
        let _ = write!(output, "\n{INDENT}{}", render_line(line, style));
    }
}

fn write_entries(output: &mut String, title: &str, entries: &[HelpEntry], style: &Style<'_>) {
    if entries.is_empty() {
        return;
    }

    let suffixes: Vec<Option<String>> = entries
        .iter()
        .map(|entry| (!entry.aliases.is_empty()).then(|| format!(", {}", entry.aliases.join(", "))))
        .collect();
    let width = entries
        .iter()
        .zip(&suffixes)
        .map(|(entry, suffix)| entry.name.len() + suffix.as_deref().map_or(0, str::len))
        .max()
        .unwrap_or(0);
    let _ = write!(output, "\n{}", style.prompt(title));
    for (entry, suffix) in entries.iter().zip(&suffixes) {
        let _ = write!(output, "\n{INDENT}{}", style.accent(&entry.name));
        let mut label_len = entry.name.len();
        if let Some(suffix) = suffix {
            output.push_str(&style.muted(suffix));
            label_len += suffix.len();
        }

        if let Some(description) = &entry.description {
            let padding = " ".repeat(width - label_len);
            let description = description.replace('\n', " ");
            let _ = write!(output, "{padding}{GAP}{}", style.muted(&description));
        }
    }
}

fn style_usage_line(line: &str, style: &Style<'_>) -> String {
    line.split(' ')
        .map(|token| {
            if token.starts_with(['<', '[', '(']) {
                style.muted(token)
            } else {
                style.accent(token)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn error_line(message: &str, theme: &Theme, colored: bool) -> String {
    if !colored {
        return format!("error: {message}");
    }

    let style = theme.style(true);
    let mut lines = message.split('\n');
    let first = lines.next().unwrap_or_default();
    let mut output = format!(
        "{}{}",
        style.error("error: "),
        style_error_head(first, &style)
    );
    for line in lines {
        output.push('\n');
        output.push_str(&style_error_detail(line, &style));
    }

    output
}

fn style_error_head(line: &str, style: &Style<'_>) -> String {
    if let Some((head, tail)) = line.split_once(POSITION_MARKER)
        && let Some((position, context)) = tail.split_once(": ")
        && let Some(snippet) = context.strip_suffix(HERE_MARKER)
    {
        return format!(
            "{}{}{}{}",
            style.error(head),
            style.muted(&format!("{POSITION_MARKER}{position}: ")),
            style.text(snippet),
            style.error(HERE_MARKER),
        );
    }

    style.error(line)
}

fn style_error_detail(line: &str, style: &Style<'_>) -> String {
    if line.is_empty() {
        return String::new();
    }

    if let Some(rest) = line.strip_prefix(INDENT) {
        let token_len = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let (token, trailing) = rest.split_at(token_len);
        return format!("{INDENT}{}{}", style.accent(token), style.muted(trailing));
    }

    if line.ends_with(':') {
        return style.prompt(line);
    }

    style.muted(line)
}

pub fn table(rows: &[Vec<String>], theme: &Theme, colored: bool) -> String {
    let column_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths: Vec<usize> = (0..column_count)
        .map(|column| {
            rows.iter()
                .filter_map(|row| row.get(column))
                .map(String::len)
                .max()
                .unwrap_or(0)
        })
        .collect();
    let style = theme.style(colored);
    let mut output = String::new();
    for row in rows {
        let last = row.len().saturating_sub(1);
        let line = row
            .iter()
            .zip(&widths)
            .enumerate()
            .map(|(column, (cell, width))| {
                let padded = if column == last {
                    cell.clone()
                } else {
                    format!("{cell:<width$}")
                };
                style_table_cell(column, cell, &padded, &style)
            })
            .collect::<Vec<_>>()
            .join("  ");
        let _ = writeln!(output, "{line}");
    }

    output
}

fn style_table_cell(column: usize, raw: &str, padded: &str, style: &Style<'_>) -> String {
    if !style.is_colored() {
        return padded.to_owned();
    }

    match column {
        0 => style.accent(padded),
        1 => match raw {
            "microsoft" => style.service(padded),
            "offline" => style.muted(padded),
            _ => style.text(padded),
        },
        _ if matches!(raw, "enabled" | "installed" | "ok") => style.info(padded),
        _ if matches!(raw, "not installed" | "mismatch") => style.warning(padded),
        _ if matches!(raw, "disabled" | "broken" | "missing") => style.error(padded),
        _ if raw == "vanilla" || is_hex_uuid(raw) => style.muted(padded),
        _ if raw.starts_with("fabric") || raw.starts_with("forge") => style.service(padded),
        _ => style.muted(padded),
    }
}

fn is_hex_uuid(value: &str) -> bool {
    value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn file_size(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let bytes_f = bytes as f64;
    if bytes >= 1024 * 1024 * 1024 {
        format!("{:.1} GiB", bytes_f / GIB)
    } else if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes_f / MIB)
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes_f / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn duration(seconds: u64) -> String {
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3_600 {
        let minutes = seconds / 60;
        let rest = seconds % 60;
        if rest == 0 {
            format!("{minutes}m")
        } else {
            format!("{minutes}m {rest}s")
        }
    } else if seconds < 86_400 {
        let hours = seconds / 3_600;
        let minutes = (seconds % 3_600) / 60;
        if minutes == 0 {
            format!("{hours}h")
        } else {
            format!("{hours}h {minutes}m")
        }
    } else {
        let days = seconds / 86_400;
        let hours = (seconds % 86_400) / 3_600;
        if hours == 0 {
            format!("{days}d")
        } else {
            format!("{days}d {hours}h")
        }
    }
}
