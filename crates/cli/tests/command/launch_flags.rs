use std::path::PathBuf;

use kiri_cli::command::{
    self,
    action::{Action, InstanceAction, InstanceSetting},
    candidates::Candidates,
};
use kiri_core::{
    instance::{QuickPlay, Resolution},
    launch::{LaunchOptions, ResolutionOverride},
    paths::Paths,
};

fn candidates() -> Candidates {
    Candidates::empty(Paths::new("/tmp/kiri-launch-flags"))
}

fn parse(line: &str) -> Action {
    command::parse(&command::build(), &candidates(), line).unwrap()
}

fn parse_err(line: &str) -> String {
    command::parse(&command::build(), &candidates(), line).unwrap_err()
}

fn suggest(line: &str) -> Vec<String> {
    command::build()
        .suggest(&candidates(), line, line.len())
        .items
        .into_iter()
        .map(|item| item.text)
        .collect()
}

#[test]
fn parses_all_launch_flags_in_any_order() {
    assert_eq!(
        parse(
            "launch main --quick-play-path /tmp/qp.json --singleplayer \"My World\" --resolution 1280 720 --demo --offline --dry-run"
        ),
        Action::Launch {
            instance: "main".to_owned(),
            dry_run: true,
            offline: true,
            options: LaunchOptions {
                resolution: Some(ResolutionOverride::Custom(Resolution {
                    width: 1280,
                    height: 720,
                })),
                demo: Some(true),
                quick_play: Some(QuickPlay::Singleplayer("My World".to_owned())),
                quick_play_path: Some(PathBuf::from("/tmp/qp.json")),
            },
        }
    );
}

#[test]
fn parses_resolution_auto_no_demo_and_realms() {
    assert_eq!(
        parse("launch main --resolution auto --no-demo --realms 42"),
        Action::Launch {
            instance: "main".to_owned(),
            dry_run: false,
            offline: false,
            options: LaunchOptions {
                resolution: Some(ResolutionOverride::Auto),
                demo: Some(false),
                quick_play: Some(QuickPlay::Realms("42".to_owned())),
                quick_play_path: None,
            },
        }
    );
}

#[test]
fn rejects_duplicate_conflicting_and_invalid_flags() {
    assert!(parse_err("launch main --dry-run --dry-run").contains("duplicate"));
    assert!(parse_err("launch main --offline --offline").contains("duplicate"));
    assert!(parse_err("launch main --demo --no-demo").contains("cannot be used together"));
    assert!(
        parse_err("launch main --singleplayer a --multiplayer b")
            .contains("cannot be used together")
    );
    assert!(parse_err("launch main --resolution 0 720").contains("greater than zero"));
    assert!(parse_err("launch main --resolution 1280").contains("expected a value"));
    assert!(parse_err("launch main --resolution foo 720").contains("invalid width"));
    assert!(parse_err("launch main --multiplayer").contains("expected a value"));
    assert!(parse_err("launch main --bogus").contains("unknown launch flag"));
}

#[test]
fn suggests_remaining_flags_and_resolution_auto() {
    let all = suggest("launch main --");
    assert!(all.contains(&"--dry-run".to_owned()));
    assert!(all.contains(&"--offline".to_owned()));
    assert!(all.contains(&"--demo".to_owned()));
    assert!(all.contains(&"--no-demo".to_owned()));
    assert!(all.contains(&"--resolution".to_owned()));
    assert!(all.contains(&"--singleplayer".to_owned()));
    assert!(all.contains(&"--multiplayer".to_owned()));
    assert!(all.contains(&"--realms".to_owned()));
    assert!(all.contains(&"--quick-play-path".to_owned()));

    let after_demo = suggest("launch main --demo --offline --singleplayer world --");
    assert!(!after_demo.contains(&"--demo".to_owned()));
    assert!(!after_demo.contains(&"--offline".to_owned()));
    assert!(!after_demo.contains(&"--no-demo".to_owned()));
    assert!(!after_demo.contains(&"--singleplayer".to_owned()));
    assert!(!after_demo.contains(&"--multiplayer".to_owned()));
    assert!(!after_demo.contains(&"--realms".to_owned()));
    assert!(after_demo.contains(&"--resolution".to_owned()));
    assert!(after_demo.contains(&"--dry-run".to_owned()));

    assert_eq!(
        suggest("launch main --resolution "),
        vec!["auto".to_owned()]
    );
    assert!(suggest("launch main --resolution 1280 ").is_empty());
    assert!(suggest("launch main --singleplayer ").is_empty());
}

#[test]
fn parses_instance_edit_launch_settings() {
    assert_eq!(
        parse("instance edit main resolution auto"),
        Action::Instance(InstanceAction::Edit {
            instance: "main".to_owned(),
            setting: Some(InstanceSetting::Resolution(None)),
        })
    );
    assert_eq!(
        parse("instance edit main resolution 1920 1080"),
        Action::Instance(InstanceAction::Edit {
            instance: "main".to_owned(),
            setting: Some(InstanceSetting::Resolution(Some(Resolution {
                width: 1920,
                height: 1080,
            }))),
        })
    );
    assert_eq!(
        parse("instance edit main demo on"),
        Action::Instance(InstanceAction::Edit {
            instance: "main".to_owned(),
            setting: Some(InstanceSetting::Demo(true)),
        })
    );
    assert_eq!(
        parse("instance edit main quick-play multiplayer play.example.com:25565"),
        Action::Instance(InstanceAction::Edit {
            instance: "main".to_owned(),
            setting: Some(InstanceSetting::QuickPlay(Some(QuickPlay::Multiplayer(
                "play.example.com:25565".to_owned()
            )))),
        })
    );
    assert_eq!(
        parse("instance edit main quick-play-path /tmp/qp.json"),
        Action::Instance(InstanceAction::Edit {
            instance: "main".to_owned(),
            setting: Some(InstanceSetting::QuickPlayPath(Some(PathBuf::from(
                "/tmp/qp.json"
            )))),
        })
    );
    assert!(parse_err("instance edit main resolution 0 720").contains("greater than zero"));
}
