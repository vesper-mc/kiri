use kiri_cli::command::action::{Action, GameFileAction};
use kiri_core::game_file::GameFileKind;

use crate::action;

#[test]
fn logs_crashes_and_screenshots_share_their_commands() {
    let instance = "main".to_owned();
    [
        (
            "log list main",
            GameFileKind::Log,
            GameFileAction::List {
                instance: instance.clone(),
            },
        ),
        (
            "crash view main",
            GameFileKind::CrashReport,
            GameFileAction::View {
                instance: instance.clone(),
                file: None,
            },
        ),
        (
            "screenshot export main a.png out",
            GameFileKind::Screenshot,
            GameFileAction::Export {
                instance,
                file: "a.png".to_owned(),
                output: Some("out".into()),
            },
        ),
    ]
    .into_iter()
    .for_each(|(input, kind, expected)| {
        assert_eq!(action(input), Action::GameFile(kind, expected));
    });
}
