use std::fmt::Write;

use crate::{shell::cells, theme::Theme, theme::ansi::CLEAR_BELOW};

#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub prompt: &'a str,
    pub text: &'a str,
    pub cursor: usize,
    pub matched: usize,
    pub is_rejected: bool,
    pub hint: &'a str,
    pub popup: &'a [String],
    pub width: usize,
    pub theme: &'a Theme,
}

#[derive(Clone, Copy, Default)]
pub struct Painted {
    cursor_cells: usize,
}

/// Counts rows instead of saving cursor, since popup scrolling invalidates the saved row.
pub fn paint(frame: &Frame, painted: &mut Painted) -> String {
    let width = frame.width.max(1);
    let prompt_width = cells::width(frame.prompt);
    let mut output = go_to_start(width, painted);
    let matched = frame.text.get(..frame.matched).unwrap_or("");
    let unmatched = &frame.text[matched.len()..];
    let unmatched_color = if frame.is_rejected {
        frame.theme.error
    } else {
        frame.theme.text
    };
    let _ = write!(
        output,
        "{CLEAR_BELOW}{}{}{}{}",
        frame.theme.prompt.wrap(frame.prompt),
        frame.theme.accent.wrap(matched),
        unmatched_color.wrap(unmatched),
        frame.theme.muted.wrap(frame.hint),
    );

    let end = prompt_width + cells::width(frame.text) + cells::width(frame.hint);
    let (end_row, end_column) = position(end, width);
    if end_column == 0 {
        output.push_str("\r\n");
    }

    for line in frame.popup {
        output.push_str("\r\n");
        output.push_str(line);
    }

    let cursor_cells = prompt_width + cells::width(&frame.text[..frame.cursor]);
    let (cursor_row, cursor_column) = position(cursor_cells, width);
    output.push('\r');
    let rows_up = end_row + frame.popup.len() - cursor_row;
    if rows_up > 0 {
        let _ = write!(output, "\x1b[{rows_up}A");
    }

    if cursor_column > 0 {
        let _ = write!(output, "\x1b[{cursor_column}C");
    }

    painted.cursor_cells = cursor_cells;
    output
}

/// Leaves the cursor where the prompt started.
pub fn erase(width: usize, painted: &mut Painted) -> String {
    if painted.cursor_cells == 0 {
        return String::new();
    }

    let mut output = go_to_start(width.max(1), painted);
    output.push_str(CLEAR_BELOW);
    *painted = Painted::default();
    output
}

/// Leaves the cursor below the text, where nothing is painted yet.
pub fn settle(frame: &Frame, painted: &mut Painted) -> String {
    let quiet = Frame {
        cursor: frame.text.len(),
        hint: "",
        popup: &[],
        ..*frame
    };
    let mut output = paint(&quiet, painted);
    let (_, column) = position(painted.cursor_cells, frame.width.max(1));
    if column != 0 {
        output.push_str("\r\n");
    }

    *painted = Painted::default();
    output
}

fn go_to_start(width: usize, painted: &Painted) -> String {
    let mut output = String::from("\r");
    let row = painted.cursor_cells / width;
    if row > 0 {
        let _ = write!(output, "\x1b[{row}A");
    }

    output
}

fn position(cells: usize, width: usize) -> (usize, usize) {
    (cells / width, cells % width)
}
