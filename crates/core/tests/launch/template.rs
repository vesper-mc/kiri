use kiri_core::launch::template::substitute;

fn lookup(key: &str) -> Option<&'static str> {
    match key {
        "name" => Some("Steve"),
        "empty" => Some(""),
        _ => None,
    }
}

#[test]
fn replaces_a_placeholder() {
    assert_eq!(substitute("--username ${name}", lookup), "--username Steve");
}

#[test]
fn replaces_every_occurrence() {
    assert_eq!(substitute("${name}:${name}", lookup), "Steve:Steve");
}

#[test]
fn a_known_key_may_be_replaced_by_nothing() {
    assert_eq!(substitute("a${empty}b", lookup), "ab");
}

#[test]
fn leaves_unknown_placeholders_as_written() {
    assert_eq!(
        substitute("${nobody} and ${name}", lookup),
        "${nobody} and Steve"
    );
}

#[test]
fn leaves_an_unterminated_placeholder_as_written() {
    assert_eq!(
        substitute("${name} then ${name", lookup),
        "Steve then ${name"
    );
}

#[test]
fn text_without_placeholders_is_unchanged() {
    assert_eq!(substitute("plain $ { } text", lookup), "plain $ { } text");
    assert_eq!(substitute("", lookup), "");
}

#[test]
fn a_substituted_value_is_not_expanded_again() {
    let lookup = |key: &str| (key == "a").then_some("${name}");

    assert_eq!(substitute("${a}", lookup), "${name}");
}

#[test]
fn handles_multibyte_text_around_placeholders() {
    assert_eq!(substitute("ü${name}ö", lookup), "üSteveö");
}
