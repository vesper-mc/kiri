use kiri_cli::command::action::{Action, ServerAction};

use crate::action;

#[test]
fn server_commands_parse() {
    let instance = "main".to_owned();
    [
        (
            "server list main",
            ServerAction::List {
                instance: instance.clone(),
            },
        ),
        (
            "server add main \"My Server\" example.org:25566",
            ServerAction::Add {
                instance: instance.clone(),
                name: "My Server".to_owned(),
                address: "example.org:25566".to_owned(),
            },
        ),
        (
            "server rm main \"My Server\"",
            ServerAction::Remove {
                instance,
                name: "My Server".to_owned(),
            },
        ),
    ]
    .into_iter()
    .for_each(|(input, expected)| assert_eq!(action(input), Action::Server(expected)));
}
