use kiri_cli::command::action::{Action, OptionsAction};

use crate::action;

#[test]
fn options_commands_parse() {
    let instance = "main".to_owned();
    [
        (
            "options list main",
            OptionsAction::List {
                instance: instance.clone(),
                key: None,
            },
        ),
        (
            "options get main fov",
            OptionsAction::List {
                instance: instance.clone(),
                key: Some("fov".to_owned()),
            },
        ),
        (
            "options set main fov 1.0",
            OptionsAction::Set {
                instance: instance.clone(),
                key: "fov".to_owned(),
                value: "1.0".to_owned(),
            },
        ),
        (
            "options save-default main",
            OptionsAction::SaveDefault { instance },
        ),
        ("options clear-default", OptionsAction::ClearDefault),
    ]
    .into_iter()
    .for_each(|(input, expected)| assert_eq!(action(input), Action::Options(expected)));
}
