mod common;

use common::{manager, source};
use kiri_command::{Command, CommandManager, Word};

#[test]
fn context_get_returns_the_parsed_value() {
    assert_eq!(manager().execute(&source(), "add 20 22").unwrap(), "42");
}

#[test]
fn context_try_get_returns_some_when_present_and_none_when_missing_or_wrong_type() {
    type Output = (Option<String>, Option<String>, Option<u32>);
    let manager: CommandManager<(), Output> =
        CommandManager::new(vec![Command::literal("run").then(
            Command::arg("value", Word::new()).executes(|ctx| {
                Ok((
                    ctx.try_get::<String>("value").cloned(),
                    ctx.try_get::<String>("missing").cloned(),
                    ctx.try_get::<u32>("value").copied(),
                ))
            }),
        )]);
    assert_eq!(
        manager.execute(&(), "run hello").unwrap(),
        (Some("hello".to_owned()), None, None)
    );
}

#[test]
#[should_panic(expected = "no argument `missing` of this type")]
fn context_get_panics_for_an_unknown_argument() {
    let manager: CommandManager<(), String> = CommandManager::new(vec![
        Command::literal("run").executes(|ctx| Ok(ctx.get::<String>("missing").clone())),
    ]);
    let _ = manager.execute(&(), "run");
}

#[test]
#[should_panic(expected = "no argument `value` of this type")]
fn context_get_panics_for_a_wrong_type() {
    let manager: CommandManager<(), String> = CommandManager::new(vec![
        Command::literal("run").then(
            Command::arg("value", Word::new())
                .executes(|ctx| Ok(ctx.get::<u32>("value").to_string())),
        ),
    ]);
    let _ = manager.execute(&(), "run x");
}

#[test]
fn earlier_arguments_are_visible_to_later_suggestions() {
    let manager: CommandManager<(), String> =
        CommandManager::new(vec![Command::literal("run").then(
            Command::arg("first", Word::new()).then(Command::arg(
                "second",
                Word::new().suggests(|ctx| {
                    vec![kiri_command::Suggestion::new(format!(
                        "{}!",
                        ctx.get::<String>("first")
                    ))]
                }),
            )),
        )]);
    let completion = manager.suggest(&(), "run hey ", 8);
    assert_eq!(completion.items[0].text, "hey!");
}

#[test]
fn examples_and_help_are_kept_on_the_node() {
    let manager: CommandManager<(), String> = CommandManager::new(vec![
        Command::literal("run")
            .help("Runs")
            .example("run now")
            .executes(|_| Ok(String::new())),
    ]);
    assert!(manager.help(&(), "run").unwrap().contains("run now"));
}

#[test]
#[should_panic(expected = "only literal commands can have aliases")]
fn alias_panics_on_an_argument_node() {
    let _ = Command::<(), String>::arg("value", Word::new()).alias("v");
}
