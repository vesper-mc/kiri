use kiri_cli::command::action::{Action, InstanceAction};
use kiri_core::other_launcher::OtherLauncher;

use crate::action;

#[test]
fn import_from_lists_or_copies() {
    assert_eq!(
        action("instance import-from prism"),
        Action::Instance(InstanceAction::ImportFrom {
            launcher: OtherLauncher::Prism,
            instance: None,
            name: None,
        })
    );
    assert_eq!(
        action("instance import-from official \"My Pack\" New"),
        Action::Instance(InstanceAction::ImportFrom {
            launcher: OtherLauncher::Official,
            instance: Some("My Pack".to_owned()),
            name: Some("New".to_owned()),
        })
    );
}
