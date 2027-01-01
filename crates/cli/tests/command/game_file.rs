use std::fs;

use kiri_cli::{
    command::{
        action::{Action, GameFileAction},
        build,
        candidates::Candidates,
        game_file,
    },
    context::Context,
};
use kiri_core::{
    client, game_file::GameFileKind, instance::Instance, paths::Paths,
    registry::instance::InstanceRegistry,
};
use kiri_registry::PersistedRegistry;

use crate::{action, common::data_home_with_manifest};

#[test]
fn logs_crashes_and_screenshots_share_their_commands() {
    let instance = "main".to_owned();
    [
        (
            "log list main",
            GameFileKind::Log,
            GameFileAction::List {
                instance: instance.clone(),
                client: None,
            },
        ),
        (
            "crash view main",
            GameFileKind::CrashReport,
            GameFileAction::View {
                instance: instance.clone(),
                file: None,
                client: None,
            },
        ),
        (
            "screenshot export main a.png out",
            GameFileKind::Screenshot,
            GameFileAction::Export {
                instance,
                file: "a.png".to_owned(),
                output: Some("out".into()),
                client: None,
            },
        ),
    ]
    .into_iter()
    .for_each(|(input, kind, expected)| {
        assert_eq!(action(input), Action::GameFile(kind, expected));
    });
}

#[test]
fn client_flag_parses_in_every_supported_position() {
    let instance = "main".to_owned();
    let alice = Some("Alice".to_owned());
    [
        (
            "log list main --client Alice",
            GameFileKind::Log,
            GameFileAction::List {
                instance: instance.clone(),
                client: alice.clone(),
            },
        ),
        (
            "log view main --client Alice",
            GameFileKind::Log,
            GameFileAction::View {
                instance: instance.clone(),
                file: None,
                client: alice.clone(),
            },
        ),
        (
            "log view main --client Alice latest.log",
            GameFileKind::Log,
            GameFileAction::View {
                instance: instance.clone(),
                file: Some("latest.log".to_owned()),
                client: alice.clone(),
            },
        ),
        (
            "log view main latest.log --client Alice",
            GameFileKind::Log,
            GameFileAction::View {
                instance: instance.clone(),
                file: Some("latest.log".to_owned()),
                client: alice.clone(),
            },
        ),
        (
            "crash export main c.txt --client Alice",
            GameFileKind::CrashReport,
            GameFileAction::Export {
                instance: instance.clone(),
                file: "c.txt".to_owned(),
                output: None,
                client: alice.clone(),
            },
        ),
        (
            "crash export main c.txt out.txt --client Alice",
            GameFileKind::CrashReport,
            GameFileAction::Export {
                instance: instance.clone(),
                file: "c.txt".to_owned(),
                output: Some("out.txt".into()),
                client: alice.clone(),
            },
        ),
        (
            "crash export main c.txt --client Alice out.txt",
            GameFileKind::CrashReport,
            GameFileAction::Export {
                instance: instance.clone(),
                file: "c.txt".to_owned(),
                output: Some("out.txt".into()),
                client: alice.clone(),
            },
        ),
        (
            "screenshot export main --client Alice a.png",
            GameFileKind::Screenshot,
            GameFileAction::Export {
                instance: instance.clone(),
                file: "a.png".to_owned(),
                output: None,
                client: alice.clone(),
            },
        ),
        (
            "screenshot export main --client Alice a.png out.png",
            GameFileKind::Screenshot,
            GameFileAction::Export {
                instance,
                file: "a.png".to_owned(),
                output: Some("out.png".into()),
                client: alice,
            },
        ),
    ]
    .into_iter()
    .for_each(|(input, kind, expected)| {
        assert_eq!(action(input), Action::GameFile(kind, expected), "{input}");
    });
}

#[test]
fn suggestions_scope_files_to_the_selected_client_and_keep_files_first() {
    let dir = data_home_with_manifest("cli_game_file_client_suggestions").join("kiri");
    let paths = Paths::new(&dir);
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let instance = Instance::new("main", "1.20.1");
    registry.add(instance.clone()).unwrap();
    let main_logs = paths.instance_game_dir(&instance.id).join("logs");
    fs::create_dir_all(&main_logs).unwrap();
    fs::write(main_logs.join("main.log"), "main").unwrap();
    let alice_dir = client::prepare_directory(&paths, &instance, "Alice").unwrap();
    fs::create_dir_all(alice_dir.join("logs")).unwrap();
    fs::write(alice_dir.join("logs/alice.log"), "alice").unwrap();

    let candidates = Candidates::load(paths);
    let commands = build();
    let texts = |input: &str| -> Vec<String> {
        commands
            .suggest(&candidates, input, input.len())
            .items
            .into_iter()
            .map(|item| item.text)
            .collect()
    };

    assert_eq!(texts("log list main --client "), vec!["Alice"]);
    assert_eq!(texts("log view main --client Alice "), vec!["alice.log"]);
    assert_eq!(texts("log view main "), vec!["main.log", "--client"]);
}

#[test]
fn execute_reads_from_client_directory_and_rejects_missing_client() {
    let data_home = data_home_with_manifest("cli_game_file_client_execute");
    let paths = Paths::new(data_home.join("kiri"));
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let instance = Instance::new("main", "1.20.1");
    registry.add(instance.clone()).unwrap();
    let alice_dir = client::prepare_directory(&paths, &instance, "Alice").unwrap();
    let alice_logs = alice_dir.join("logs");
    fs::create_dir_all(&alice_logs).unwrap();
    fs::write(alice_logs.join("latest.log"), "from alice\n").unwrap();
    let exported = data_home.join("alice.log");
    let context = Context::new(paths);

    game_file::execute(
        &context,
        GameFileKind::Log,
        GameFileAction::List {
            instance: "main".to_owned(),
            client: Some("Alice".to_owned()),
        },
    )
    .unwrap();
    game_file::execute(
        &context,
        GameFileKind::Log,
        GameFileAction::View {
            instance: "main".to_owned(),
            file: None,
            client: Some("Alice".to_owned()),
        },
    )
    .unwrap();
    game_file::execute(
        &context,
        GameFileKind::Log,
        GameFileAction::Export {
            instance: "main".to_owned(),
            file: "latest.log".to_owned(),
            output: Some(exported.clone()),
            client: Some("Alice".to_owned()),
        },
    )
    .unwrap();
    assert_eq!(fs::read_to_string(exported).unwrap(), "from alice\n");
    assert!(
        game_file::execute(
            &context,
            GameFileKind::Log,
            GameFileAction::List {
                instance: "main".to_owned(),
                client: Some("Missing".to_owned()),
            },
        )
        .is_err()
    );
}
