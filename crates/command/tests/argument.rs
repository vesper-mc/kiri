mod common;

use common::{manager, source};
use kiri_command::{Argument, Command, CommandManager, Greedy, U32, Word};

type Tree = CommandManager<(), String>;

fn one_argument(argument: impl Argument<(), String>) -> Tree {
    CommandManager::new(vec![
        Command::literal("run")
            .then(Command::arg("value", argument).executes(|_| Ok("ok".to_string()))),
    ])
}

#[test]
fn word_reads_a_quoted_token() {
    let manager =
        CommandManager::new(vec![
            Command::literal("run").then(
                Command::arg("value", Word::new())
                    .executes(|ctx| Ok(ctx.get::<String>("value").clone())),
            ),
        ]);
    assert_eq!(manager.execute(&(), "run 'a b'").unwrap(), "a b");
    assert_eq!(manager.execute(&(), "run plain").unwrap(), "plain");
}

#[test]
fn word_rejects_an_unterminated_quote() {
    let error = one_argument(Word::new())
        .execute(&(), "run 'a b")
        .unwrap_err();
    assert!(error.starts_with("unterminated quote at position 8"));
}

#[test]
fn greedy_takes_the_rest_of_the_line() {
    let manager = CommandManager::new(vec![Command::literal("run").then(
        Command::arg("value", Greedy).executes(|ctx| Ok(ctx.get::<String>("value").clone())),
    )]);
    assert_eq!(manager.execute(&(), "run a  b 'c").unwrap(), "a  b 'c");
}

#[test]
fn u32_parses_numbers() {
    let manager =
        CommandManager::new(vec![
            Command::literal("run").then(
                Command::arg("value", U32)
                    .executes(|ctx| Ok((ctx.get::<u32>("value") + 1).to_string())),
            ),
        ]);
    assert_eq!(manager.execute(&(), "run 41").unwrap(), "42");
}

#[test]
fn u32_reports_what_it_found() {
    let error = one_argument(U32).execute(&(), "run 12x").unwrap_err();
    assert_eq!(
        error,
        "Expected a number, found '12x' at position 7: run 12x<--[HERE]"
    );
}

#[test]
fn u32_rejects_negative_numbers() {
    assert!(one_argument(U32).execute(&(), "run -1").is_err());
}

#[test]
fn many_collects_every_token() {
    let result = manager()
        .execute(&source(), r#"echo "-Dfoo=bar baz" -XX:+UseZGC"#)
        .unwrap();
    assert_eq!(result, "-Dfoo=bar baz|-XX:+UseZGC");
}

#[test]
fn many_without_tokens_leaves_the_command_incomplete() {
    assert_eq!(
        manager().execute(&source(), "echo").unwrap_err(),
        "Incomplete command at position 4: echo<--[HERE]"
    );
}

#[test]
fn many_fails_on_an_unterminated_quote() {
    assert!(manager().execute(&source(), "echo a 'b").is_err());
}

#[test]
fn many_keeps_suggesting_for_every_token() {
    let completion = manager().suggest(&source(), "echo a b ", 9);
    assert_eq!(completion.start, 9);
    assert_eq!(completion.expected[0].label, "<words>");
}

#[test]
fn word_preserve_order_keeps_the_given_order() {
    let items = manager().suggest(&source(), "versions ", 9).items;
    let texts: Vec<&str> = items.iter().map(|item| item.text.as_str()).collect();
    assert_eq!(texts, ["1.21", "1.9", "1.10"]);
}

#[test]
fn word_without_preserve_order_sorts_alphabetically() {
    let items = manager().suggest(&source(), "tag ", 4).items;
    let texts: Vec<&str> = items.iter().map(|item| item.text.as_str()).collect();
    assert_eq!(texts, ["a", "b"]);
}
