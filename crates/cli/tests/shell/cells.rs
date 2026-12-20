use kiri_cli::shell::cells::{padding, truncate, width};

#[test]
fn width_counts_characters_not_bytes() {
    assert_eq!(width("añb"), 3);
}

#[test]
fn text_that_fits_is_kept() {
    assert_eq!(truncate("abc", 3), "abc");
}

#[test]
fn text_that_is_too_long_ends_in_an_ellipsis_within_the_width() {
    assert_eq!(truncate("abcdef", 4), "abc…");
}

#[test]
fn a_width_of_zero_leaves_nothing() {
    assert_eq!(truncate("abc", 0), "");
}

#[test]
fn padding_fills_up_to_the_target() {
    assert_eq!(padding("ab", 5), "   ");
}

#[test]
fn padding_is_empty_when_the_text_is_already_wide_enough() {
    assert_eq!(padding("abcdef", 3), "");
}

#[test]
fn width_accounts_for_wide_cjk_emoji_and_combining_marks() {
    assert_eq!(width("漢字"), 4);
    assert_eq!(width("a😀b"), 4);
    assert_eq!(width("e\u{0301}"), 1);
}

#[test]
fn truncate_and_padding_respect_wide_characters() {
    assert_eq!(truncate("漢字abc", 4), "漢…");
    assert_eq!(truncate("漢字abc", 5), "漢字…");
    assert_eq!(padding("漢", 4), "  ");
}
