use kiri_command::{Completion, ExpectedArg, Suggestion};

use crate::{ansi::RESET, cells, theme::Theme};

pub const MAX_ROWS: usize = 6;
const COLUMN_GAP: usize = 3;
const MIN_DESCRIPTION_WIDTH: usize = 4;
const QUOTES: [char; 2] = ['"', '\''];

/// `typed` is what the user wrote of the word being completed. Every line is narrower than `width`.
pub fn live_lines(
    completion: &Completion,
    typed: &str,
    width: usize,
    max_rows: usize,
    theme: &Theme,
) -> Vec<String> {
    let room = width.saturating_sub(1);
    let typed = typed.trim_start_matches(QUOTES);
    if completion.items.is_empty() {
        return completion
            .expected
            .iter()
            .take(max_rows)
            .map(|expected| expected_line(expected, room, theme))
            .collect();
    }

    let hidden = completion.items.len().saturating_sub(max_rows);
    let listed = if hidden > 0 { max_rows - 1 } else { max_rows };
    let items = &completion.items[..listed.min(completion.items.len())];
    let name_width = items
        .iter()
        .map(|item| cells::width(&item.text))
        .max()
        .unwrap_or(0)
        .min(room);
    let mut lines: Vec<String> = items
        .iter()
        .map(|item| item_line(item, typed, name_width, room, theme))
        .collect();
    if hidden > 0 {
        lines.push(theme.muted.wrap(&format!("+{} more", hidden + 1)));
    }

    lines
}

fn item_line(
    item: &Suggestion,
    typed: &str,
    name_width: usize,
    room: usize,
    theme: &Theme,
) -> String {
    let name = cells::truncate(&item.text, name_width);
    let matched = matching_prefix_length(&name, typed);
    let (head, tail) = name.split_at(matched);
    let mut line = format!("{}{}", theme.accent.wrap(head), theme.text.wrap(tail));
    let description_room = room.saturating_sub(name_width + COLUMN_GAP);
    if let Some(description) = &item.description
        && description_room >= MIN_DESCRIPTION_WIDTH
    {
        let description = description.replace('\n', " ");
        line.push_str(&cells::padding(&name, name_width + COLUMN_GAP));
        line.push_str(
            &theme
                .muted
                .wrap(&cells::truncate(&description, description_room)),
        );
    }

    line
}

fn expected_line(expected: &ExpectedArg, room: usize, theme: &Theme) -> String {
    let mut text = expected.label.clone();
    if let Some(description) = &expected.description {
        text.push_str(&" ".repeat(COLUMN_GAP));
        text.push_str(&description.replace('\n', " "));
    }

    format!(
        "{}{}{RESET}",
        theme.muted.italic_fg(),
        cells::truncate(&text, room)
    )
}

fn matching_prefix_length(text: &str, typed: &str) -> usize {
    text.chars()
        .zip(typed.chars())
        .take_while(|(shown, wanted)| shown.to_lowercase().eq(wanted.to_lowercase()))
        .map(|(shown, _)| shown.len_utf8())
        .sum()
}
