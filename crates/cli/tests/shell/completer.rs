use kiri_cli::shell::completer::{CommandCompleter, Completer};
use kiri_command::{Command, CommandManager, Suggestion, Word};

fn greetings() -> CommandManager<Vec<String>, ()> {
    let names = Word::new().suggests(|ctx: &kiri_command::Context<Vec<String>, ()>| {
        ctx.source.iter().map(Suggestion::new).collect()
    });
    CommandManager::new(vec![
        Command::literal("greet").then(Command::arg("name", names).executes(|_| Ok(()))),
    ])
}

#[test]
fn completes_with_the_commands_and_their_source() {
    let commands = greetings();
    let names = vec!["alex".to_owned(), "steve".to_owned()];
    let completer = CommandCompleter::new(&commands, &names);

    let completion = completer.suggest("greet s", 7);

    assert_eq!(completion.start, 6);
    assert_eq!(completion.items, [Suggestion::new("steve")]);
}

fn matched_by(completer: impl Completer, text: &str) -> usize {
    completer.matched(text)
}

#[test]
fn a_reference_completes_like_the_completer_itself() {
    let commands = greetings();
    let names = Vec::new();
    let completer = CommandCompleter::new(&commands, &names);

    assert_eq!(completer.matched("greet alex now"), 10);
    assert_eq!(matched_by(&completer, "greet alex now"), 10);
}
