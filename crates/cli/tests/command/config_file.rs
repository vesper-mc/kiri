use std::fs;

use kiri_cli::command::{
    action::{Action, ConfigFileAction},
    config_file::config_files,
};

use crate::{action, common::data_home_with_manifest};

#[test]
fn config_commands_parse() {
    assert_eq!(
        action("config list main"),
        Action::ConfigFile(ConfigFileAction::List {
            instance: "main".to_owned(),
        })
    );
    assert_eq!(
        action("config edit main sodium/options.json"),
        Action::ConfigFile(ConfigFileAction::Edit {
            instance: "main".to_owned(),
            file: "sodium/options.json".to_owned(),
        })
    );
}

#[test]
fn config_files_are_listed_with_their_directories() {
    let directory = data_home_with_manifest("cli-config-files").join("config");
    fs::create_dir_all(directory.join("sodium")).unwrap();
    fs::write(directory.join("sodium/options.json"), "").unwrap();
    fs::write(directory.join("a.toml"), "").unwrap();

    assert_eq!(config_files(&directory), ["a.toml", "sodium/options.json"]);
    assert!(config_files(&directory.join("missing")).is_empty());
}
