use kiri_command::{Reader, UnterminatedQuote, quote, quote_argv};

fn token(input: &str) -> Result<String, UnterminatedQuote> {
    Reader::new(input).read_token()
}

fn tokens(input: &str) -> Vec<String> {
    let mut reader = Reader::new(input);
    let mut tokens = Vec::new();
    loop {
        reader.skip_whitespace();
        if reader.is_at_end() {
            return tokens;
        }

        tokens.push(reader.read_token().unwrap());
    }
}

#[test]
fn skip_whitespace_moves_to_the_next_word() {
    let mut reader = Reader::new("  \t word");
    reader.skip_whitespace();
    assert_eq!(reader.cursor(), 4);
    assert_eq!(reader.remaining(), "word");
}

#[test]
fn read_word_stops_at_whitespace() {
    let mut reader = Reader::new("one two");
    assert_eq!(reader.read_word(), "one");
    assert_eq!(reader.remaining(), " two");
    assert!(reader.is_at_separator());
    assert!(!reader.is_at_end());
}

#[test]
fn read_word_takes_the_rest_without_whitespace() {
    let mut reader = Reader::new("last");
    assert_eq!(reader.read_word(), "last");
    assert!(reader.is_at_end());
    assert!(reader.is_at_separator());
}

#[test]
fn reading_from_a_cursor_and_moving_it() {
    let mut reader = Reader::at("ab cd", 3);
    assert_eq!(reader.read_word(), "cd");
    reader.set_cursor(0);
    assert_eq!(reader.read_word(), "ab");
}

#[test]
fn read_rest_consumes_everything() {
    let mut reader = Reader::at("a b c", 2);
    assert_eq!(reader.read_rest(), "b c");
    assert!(reader.is_at_end());
}

#[test]
fn single_quotes_keep_everything_literal() {
    assert_eq!(token(r#"'b  \n "c"'"#).unwrap(), r#"b  \n "c""#);
}

#[test]
fn double_quotes_only_escape_quotes_and_backslashes() {
    assert_eq!(token(r#""say \"hi\"""#).unwrap(), r#"say "hi""#);
    assert_eq!(token(r#""back\\slash""#).unwrap(), r"back\slash");
    assert_eq!(token(r#""keeps \n""#).unwrap(), r"keeps \n");
}

#[test]
fn empty_quotes_make_an_empty_token() {
    assert_eq!(tokens(r#"a '' b"#), ["a", "", "b"]);
    assert_eq!(tokens(r#""""#), [""]);
}

#[test]
fn quoted_and_plain_parts_join_into_one_token() {
    assert_eq!(
        token(r#"-Dname="two words"x"#).unwrap(),
        "-Dname=two wordsx"
    );
}

#[test]
fn an_unterminated_quote_is_an_error() {
    assert_eq!(token("'b c"), Err(UnterminatedQuote));
    assert_eq!(token(r#""b c"#), Err(UnterminatedQuote));
    assert_eq!(UnterminatedQuote.to_string(), "unterminated quote");
}

#[test]
fn read_token_stops_at_unquoted_whitespace() {
    let mut reader = Reader::new("a 'b c' d");
    assert_eq!(reader.read_token().unwrap(), "a");
    assert_eq!(reader.remaining(), " 'b c' d");
}

#[test]
fn multibyte_text_is_kept() {
    assert_eq!(tokens("ü 'ö ä'"), ["ü", "ö ä"]);
}

#[cfg(unix)]
#[test]
fn a_backslash_escapes_the_next_character_outside_quotes() {
    assert_eq!(tokens(r"a\ b c"), ["a b", "c"]);
    assert_eq!(tokens(r"a\\b"), [r"a\b"]);
}

#[test]
fn quote_leaves_plain_arguments_alone() {
    assert_eq!(quote("1.20.1"), "1.20.1");
    assert_eq!(quote("-Xmx2G"), "-Xmx2G");
}

#[test]
fn quote_wraps_whitespace_and_empty_arguments() {
    assert_eq!(quote("two words"), "'two words'");
    assert_eq!(quote(""), "''");
}

#[test]
fn quote_uses_double_quotes_when_the_argument_has_a_single_quote() {
    assert_eq!(quote("it's"), r#""it's""#);
    assert_eq!(quote(r#"a"b'c"#), r#""a\"b'c""#);
}

#[test]
fn quote_argv_round_trips_through_read_token() {
    let args: Vec<String> = ["instance", "add", "my pack", "", "it's \"x\"", "plain"]
        .into_iter()
        .map(String::from)
        .collect();
    assert_eq!(tokens(&quote_argv(&args)), args);
}

#[cfg(unix)]
#[test]
fn quote_argv_round_trips_backslashes() {
    let args = vec![r"a\b".to_string(), r"c\ d".to_string()];
    assert_eq!(tokens(&quote_argv(&args)), args);
}
