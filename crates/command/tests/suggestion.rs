use kiri_command::Suggestion;

#[test]
fn new_has_no_description() {
    assert_eq!(Suggestion::new("fast").description, None);
}

#[test]
fn described_keeps_the_description() {
    let suggestion = Suggestion::described("fast", "Runs fast");
    assert_eq!(suggestion.text, "fast");
    assert_eq!(suggestion.description.as_deref(), Some("Runs fast"));
}

#[test]
fn starts_with_ignore_case_matches_prefixes() {
    let suggestion = Suggestion::new("Alpha");
    assert!(suggestion.starts_with_ignore_case(""));
    assert!(suggestion.starts_with_ignore_case("al"));
    assert!(suggestion.starts_with_ignore_case("ALPHA"));
    assert!(!suggestion.starts_with_ignore_case("alphas"));
    assert!(!suggestion.starts_with_ignore_case("b"));
}

#[test]
fn starts_with_ignore_case_does_not_split_multibyte_characters() {
    assert!(!Suggestion::new("ü").starts_with_ignore_case("u"));
}
