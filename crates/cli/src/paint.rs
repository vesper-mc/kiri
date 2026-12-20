use std::fmt::Write;

use crate::{ansi::CLEAR_BELOW, cells, theme::Theme};

pub const PROMPT: &str = "kiri> ";
const PROMPT_WIDTH: usize = PROMPT.len();

#[derive(Clone, Copy)]
pub struct Frame<'a> {
    pub text: &'a str,
    pub cursor: usize,
    /// Bytes of `text` that parse, drawn in the accent color.
    pub matched: usize,
    pub is_rejected: bool,
    pub hint: &'a str,
    pub popup: &'a [String],
    pub width: usize,
    pub theme: &'a Theme,
}

/// Cell offset from the prompt's first cell where the terminal cursor was left.
#[derive(Clone, Copy, Default)]
pub struct Painted {
    cursor_cells: usize,
}

/// Redraws the prompt, the hint and the popup in place, and leaves the cursor on the edit position.
/// Rows are counted instead of saving the cursor, because the saved row goes stale when the popup scrolls the screen.
pub fn paint(frame: &Frame, painted: &mut Painted) -> String {
    let width = frame.width.max(1);
    let mut output = String::from("\r");
    let previous_row = painted.cursor_cells / width;
    if previous_row > 0 {
        let _ = write!(output, "\x1b[{previous_row}A");
    }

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
        frame.theme.prompt.wrap(PROMPT),
        frame.theme.accent.wrap(matched),
        unmatched_color.wrap(unmatched),
        frame.theme.muted.wrap(frame.hint),
    );

    let end = PROMPT_WIDTH + cells::width(frame.text) + cells::width(frame.hint);
    let (end_row, end_column) = position(end, width);
    if end_column == 0 {
        output.push_str("\r\n");
    }

    for line in frame.popup {
        output.push_str("\r\n");
        output.push_str(line);
    }

    let cursor_cells = PROMPT_WIDTH + cells::width(&frame.text[..frame.cursor]);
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

/// Redraws without hint and popup and moves to the line below, ready for the output of a command.
pub fn settle(frame: &Frame, painted: &mut Painted) -> String {
    let quiet = Frame {
        cursor: frame.text.len(),
        hint: "",
        popup: &[],
        ..*frame
    };
    let mut output = paint(&quiet, painted);
    let (_, column) = position(PROMPT_WIDTH + cells::width(frame.text), frame.width.max(1));
    if column != 0 {
        output.push_str("\r\n");
    }

    output
}

fn position(cells: usize, width: usize) -> (usize, usize) {
    (cells / width, cells % width)
}
