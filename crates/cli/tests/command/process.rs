use kiri_cli::command::{
    action::{Action, GameFileAction, LogTailAction, StopAction},
    build,
    candidates::Candidates,
};
use kiri_core::{
    game_file::GameFileKind,
    instance::Instance,
    paths::Paths,
    registry::instance::InstanceRegistry,
    running::{self, RunId, RunningInstance, StartedProcess},
    time::unix_seconds,
};
use kiri_meta::side::Side;
use kiri_registry::PersistedRegistry;

use crate::{action, common::data_home_with_manifest, error, suggested};

#[test]
fn ps_parses_with_and_without_instance() {
    assert_eq!(action("ps"), Action::Ps { instance: None });
    assert_eq!(action("running"), Action::Ps { instance: None });
    assert_eq!(
        action("ps main"),
        Action::Ps {
            instance: Some("main".to_owned())
        }
    );
    assert!(suggested("ps ").contains(&"main".to_owned()));
}

#[test]
fn stop_parses_all_targets_and_flags() {
    assert_eq!(
        action("stop main"),
        Action::Stop(StopAction {
            instance: Some("main".to_owned()),
            client: None,
            all: false,
            force: false,
        })
    );
    assert_eq!(
        action("stop main --force --client Alice"),
        Action::Stop(StopAction {
            instance: Some("main".to_owned()),
            client: Some("Alice".to_owned()),
            all: false,
            force: true,
        })
    );
    assert_eq!(
        action("stop main --all --force"),
        Action::Stop(StopAction {
            instance: Some("main".to_owned()),
            client: None,
            all: true,
            force: true,
        })
    );
    assert_eq!(
        action("stop --all"),
        Action::Stop(StopAction {
            instance: None,
            client: None,
            all: true,
            force: false,
        })
    );
    assert_eq!(
        action("stop --all --force"),
        Action::Stop(StopAction {
            instance: None,
            client: None,
            all: true,
            force: true,
        })
    );
    assert_eq!(
        action("stop --force --all"),
        Action::Stop(StopAction {
            instance: None,
            client: None,
            all: true,
            force: true,
        })
    );

    assert!(error("stop main --client Alice --all").contains("cannot be used together"));
    assert!(error("stop main --client Alice --client Bob").contains("duplicate"));
    assert!(error("stop main --client").contains("expected a value"));
    assert!(error("stop main --client \"\"").contains("cannot be empty"));
    assert!(error("stop main --bogus").contains("unknown stop flag"));
}

#[test]
fn stop_suggests_live_running_instances_and_clients() {
    let dir = data_home_with_manifest("cli_stop_suggestions").join("kiri");
    let paths = Paths::new(&dir);
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let instance = Instance::new("main", "1.20.1");
    registry.add(instance.clone()).unwrap();

    let run_id = RunId::generate();
    let _lock = running::hold_run_lock(&paths, &run_id).unwrap();
    running::register(
        &paths,
        &RunningInstance {
            id: run_id,
            instance_id: instance.id,
            instance: instance.name,
            side: Side::Client,
            client: Some("Alice".to_owned()),
            pid: 1234,
            pgid: Some(1234),
            process: StartedProcess::Java,
            background: true,
            started_at: unix_seconds(),
            game_directory: dir.join("game"),
            output_log: None,
            java_runtime: None,
        },
    )
    .unwrap();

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

    let root = texts("stop ");
    assert!(root.contains(&"main".to_owned()));
    assert!(root.contains(&"--all".to_owned()));
    assert!(root.contains(&"--force".to_owned()));
    assert_eq!(texts("stop main --client "), vec!["Alice"]);
    let after_force = texts("stop main --force ");
    assert!(!after_force.contains(&"--force".to_owned()));
    assert!(after_force.contains(&"--client".to_owned()));
    assert!(after_force.contains(&"--all".to_owned()));
}

#[test]
fn logs_and_log_follow_parse_without_breaking_subcommands() {
    assert_eq!(
        action("logs main"),
        Action::LogTail(LogTailAction {
            instance: "main".to_owned(),
            client: None,
            follow: false,
            lines: None,
        })
    );
    assert_eq!(
        action("log main --lines 10 --follow --client Alice"),
        Action::LogTail(LogTailAction {
            instance: "main".to_owned(),
            client: Some("Alice".to_owned()),
            follow: true,
            lines: Some(10),
        })
    );
    assert_eq!(
        action("log main -f -n 5"),
        Action::LogTail(LogTailAction {
            instance: "main".to_owned(),
            client: None,
            follow: true,
            lines: Some(5),
        })
    );
    assert_eq!(
        action("log follow main --lines 3 --client Bob"),
        Action::LogTail(LogTailAction {
            instance: "main".to_owned(),
            client: Some("Bob".to_owned()),
            follow: true,
            lines: Some(3),
        })
    );
    assert_eq!(
        action("log tail main"),
        Action::LogTail(LogTailAction {
            instance: "main".to_owned(),
            client: None,
            follow: true,
            lines: None,
        })
    );

    assert_eq!(
        action("log list main"),
        Action::GameFile(
            GameFileKind::Log,
            GameFileAction::List {
                instance: "main".to_owned(),
                client: None,
            }
        )
    );
    assert_eq!(
        action("log view main"),
        Action::GameFile(
            GameFileKind::Log,
            GameFileAction::View {
                instance: "main".to_owned(),
                file: None,
                client: None,
            }
        )
    );
    assert_eq!(
        action("log export main latest.log"),
        Action::GameFile(
            GameFileKind::Log,
            GameFileAction::Export {
                instance: "main".to_owned(),
                file: "latest.log".to_owned(),
                output: None,
                client: None,
            }
        )
    );

    assert!(error("log follow main --follow").contains("unknown log flag"));
    assert!(error("logs main --follow -f").contains("duplicate"));
    assert!(error("logs main --lines abc").contains("expected a non-negative integer"));
    assert!(error("logs main --lines").contains("expected a value"));
    assert!(error("logs main --client").contains("expected a value"));
}
