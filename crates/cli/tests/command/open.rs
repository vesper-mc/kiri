use kiri_cli::command::{
    action::{Action, InstanceAction},
    open::editor_command,
};

use crate::action;

#[test]
fn instance_open_parses() {
    assert_eq!(
        action("instance open main"),
        Action::Instance(InstanceAction::Open {
            instance: "main".to_owned(),
        })
    );
}

#[test]
fn an_editor_can_have_arguments() {
    let (program, arguments) = editor_command("code --wait -n");

    assert_eq!(program, "code");
    let arguments: Vec<_> = arguments
        .map(|argument| argument.as_ref().to_owned())
        .collect();
    assert_eq!(arguments, ["--wait", "-n"]);
}
