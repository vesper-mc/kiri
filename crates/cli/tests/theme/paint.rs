use kiri_cli::{
    shell::PROMPT,
    theme::Theme,
    theme::paint::{Frame, Painted, erase, paint, settle},
    theme::palettes,
};

fn frame<'a>(
    text: &'a str,
    cursor: usize,
    popup: &'a [String],
    width: usize,
    theme: &'a Theme,
) -> Frame<'a> {
    Frame {
        prompt: PROMPT,
        text,
        cursor,
        matched: text.len(),
        is_rejected: false,
        hint: "",
        popup,
        width,
        theme,
    }
}

#[test]
fn a_first_paint_starts_the_line_clears_below_and_writes_the_prompt() {
    let default = Theme::default();
    let output = paint(&frame("run", 3, &[], 80, &default), &mut Painted::default());

    assert!(output.starts_with("\r\x1b[J"));
    assert!(output.contains(PROMPT));
    assert!(output.contains("run"));
}

#[test]
fn the_cursor_is_placed_by_column_after_the_prompt() {
    let default = Theme::default();
    let output = paint(&frame("run", 1, &[], 80, &default), &mut Painted::default());

    assert!(output.ends_with("\r\x1b[7C"));
}

#[test]
fn the_cursor_at_the_start_of_the_row_needs_no_move() {
    let default = Theme::default();
    let output = paint(&frame("", 0, &[], 80, &default), &mut Painted::default());

    assert!(output.ends_with("\r\x1b[6C"));
}

#[test]
fn popup_lines_go_below_and_the_cursor_returns_to_the_prompt_row() {
    let default = Theme::default();
    let popup = vec!["one".to_owned(), "two".to_owned()];

    let output = paint(
        &frame("run", 3, &popup, 80, &default),
        &mut Painted::default(),
    );

    assert!(output.contains("\r\none\r\ntwo"));
    assert!(output.ends_with("\r\x1b[2A\x1b[9C"));
}

#[test]
fn text_wrapping_to_a_second_row_puts_the_cursor_on_that_row() {
    let default = Theme::default();
    let output = paint(
        &frame("abcdefgh", 8, &[], 10, &default),
        &mut Painted::default(),
    );

    assert!(output.ends_with("\r\x1b[4C"));
}

#[test]
fn text_filling_a_row_exactly_moves_on_to_the_next_row() {
    let default = Theme::default();
    let output = paint(
        &frame("abcd", 4, &[], 10, &default),
        &mut Painted::default(),
    );

    assert!(output.contains("abcd\r\n"));
    assert!(output.ends_with("\r"));
}

#[test]
fn the_next_paint_first_moves_up_to_the_prompt_row() {
    let default = Theme::default();
    let mut painted = Painted::default();
    paint(&frame("abcdefgh", 8, &[], 10, &default), &mut painted);

    let output = paint(&frame("abcdefgh", 8, &[], 10, &default), &mut painted);

    assert!(output.starts_with("\r\x1b[1A\x1b[J"));
}

#[test]
fn the_cursor_in_the_middle_of_wrapped_text_moves_up_from_the_end() {
    let default = Theme::default();
    let output = paint(
        &frame("abcdefgh", 2, &[], 10, &default),
        &mut Painted::default(),
    );

    assert!(output.ends_with("\r\x1b[1A\x1b[8C"));
}

#[test]
fn the_hint_is_written_dimmed_after_the_text() {
    let default = Theme::default();
    let mut frame = frame("ver", 3, &[], 80, &default);
    frame.hint = "sions";

    let output = paint(&frame, &mut Painted::default());

    assert!(output.contains("ver\x1b[2msions\x1b[0m"));
    assert!(output.ends_with("\x1b[9C"));
}

#[test]
fn rejected_text_is_drawn_in_the_error_color_in_the_default_theme() {
    let default = Theme::default();
    let mut frame = frame("run xx", 6, &[], 80, &default);
    frame.matched = 3;
    frame.is_rejected = true;

    let output = paint(&frame, &mut Painted::default());

    assert!(output.contains("run\x1b[31m xx\x1b[0m"), "{output:?}");
}

#[test]
fn a_colored_theme_styles_prompt_matched_and_rejected_text() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let mut frame = frame("run xx", 6, &[], 80, &mocha);
    frame.matched = 3;
    frame.is_rejected = true;

    let output = paint(&frame, &mut Painted::default());

    assert!(output.contains(&mocha.prompt.wrap(PROMPT)));
    assert!(output.contains(&mocha.accent.wrap("run")));
    assert!(output.contains(&mocha.error.wrap(" xx")));
}

#[test]
fn settling_drops_hint_and_popup_and_moves_to_the_next_line() {
    let default = Theme::default();
    let popup = vec!["one".to_owned()];
    let mut frame = frame("run", 1, &popup, 80, &default);
    frame.hint = " 1.20";

    let output = settle(&frame, &mut Painted::default());

    assert!(!output.contains("one"));
    assert!(!output.contains("1.20"));
    assert!(output.ends_with("\x1b[9C\r\n"));
}

#[test]
fn settling_a_row_filled_exactly_adds_no_second_line_break() {
    let default = Theme::default();
    let output = settle(
        &frame("abcd", 4, &[], 10, &default),
        &mut Painted::default(),
    );

    assert_eq!(output.matches("\r\n").count(), 1);
}

#[test]
fn resize_recomputes_the_previous_row_from_the_new_width() {
    let default = Theme::default();
    let mut painted = Painted::default();
    paint(&frame("abcdefgh", 8, &[], 80, &default), &mut painted);

    let shrunk = paint(&frame("abcdefgh", 8, &[], 10, &default), &mut painted);
    assert!(shrunk.starts_with("\r\x1b[1A\x1b[J"), "{shrunk:?}");

    let grown = paint(&frame("abcdefgh", 8, &[], 80, &default), &mut painted);
    assert!(grown.starts_with("\r\x1b[J"), "{grown:?}");
}

#[test]
fn erasing_clears_from_the_start_of_the_prompt() {
    let default = Theme::default();
    let mut painted = Painted::default();
    let text = "a".repeat(30);
    paint(&frame(&text, 30, &[], 20, &default), &mut painted);

    assert_eq!(erase(20, &mut painted), "\r\x1b[1A\x1b[J");
}

#[test]
fn erasing_does_nothing_when_nothing_is_painted() {
    let default = Theme::default();
    let mut painted = Painted::default();

    assert_eq!(erase(80, &mut painted), "");
    paint(&frame("run", 3, &[], 80, &default), &mut painted);
    erase(80, &mut painted);
    assert_eq!(erase(80, &mut painted), "");
}

#[test]
fn a_paint_after_settling_starts_on_its_own_row() {
    let default = Theme::default();
    let mut painted = Painted::default();
    let text = "a".repeat(30);
    settle(&frame(&text, 30, &[], 20, &default), &mut painted);

    assert!(paint(&frame("", 0, &[], 20, &default), &mut painted).starts_with("\r\x1b[J"));
}
