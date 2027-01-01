use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use kiri_cli::command::{
    self,
    action::{Action, InstanceAction, InstanceSetting},
    candidates::Candidates,
    launch_flags::LaunchFlags,
};
use kiri_core::{
    instance::{QuickPlay, Resolution},
    launch::{LaunchOptions, ResolutionOverride, headless::HeadlessMode},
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
            flags: LaunchFlags {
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
                    ..LaunchOptions::default()
                },
                ..LaunchFlags::default()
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
            flags: LaunchFlags {
                dry_run: false,
                offline: false,
                options: LaunchOptions {
                    resolution: Some(ResolutionOverride::Auto),
                    demo: Some(false),
                    quick_play: Some(QuickPlay::Realms("42".to_owned())),
                    quick_play_path: None,
                    ..LaunchOptions::default()
                },
                ..LaunchFlags::default()
            },
        }
    );
}

#[test]
fn parses_settings_for_a_single_launch() {
    let (action, json) = command::parse_line(
        &command::build(),
        &candidates(),
        "launch main --json --player Alex --jvm-arg -Xmx4G --env A=1 --jvm-arg \"-Dkey=two words\" --env B=x=y --env A=2",
    )
    .unwrap();
    assert!(json);
    assert_eq!(
        action,
        Action::Launch {
            instance: "main".to_owned(),
            flags: LaunchFlags {
                player: Some("Alex".to_owned()),
                options: LaunchOptions {
                    jvm_args: vec!["-Xmx4G".to_owned(), "-Dkey=two words".to_owned()],
                    env: BTreeMap::from([
                        ("A".to_owned(), "2".to_owned()),
                        ("B".to_owned(), "x=y".to_owned()),
                    ]),
                    ..LaunchOptions::default()
                },
                ..LaunchFlags::default()
            },
        }
    );
}

#[test]
fn rejects_invalid_settings_for_a_single_launch() {
    let (action, json) = command::parse_line(
        &command::build(),
        &candidates(),
        "launch main --dry-run --json",
    )
    .unwrap();
    assert!(json);
    assert_eq!(
        action,
        Action::Launch {
            instance: "main".to_owned(),
            flags: LaunchFlags {
                dry_run: true,
                ..LaunchFlags::default()
            },
        }
    );
    assert!(parse_err("launch main --player A --player B").contains("duplicate"));
    assert!(parse_err("launch main --player").contains("expected a value"));
    assert!(parse_err("launch main --jvm-arg \"\"").contains("cannot be empty"));
    assert!(parse_err("launch main --env NAME").contains("expected KEY=VALUE"));
    assert!(parse_err("launch main --env =x").contains("name cannot be empty"));
}

#[test]
fn suggests_repeatable_flags_again_and_the_others_once() {
    let remaining = suggest("launch main --player A --jvm-arg -Xmx1G --env A=1 --");

    for repeatable in ["--jvm-arg", "--env"] {
        assert!(remaining.contains(&repeatable.to_owned()), "{repeatable}");
    }

    assert!(!remaining.contains(&"--player".to_owned()), "--player");

    assert!(suggest("launch main --player ").is_empty());
}

#[test]
fn parses_headless_with_and_without_a_mode() {
    let headless = |line| match parse(line) {
        Action::Launch { flags, .. } => (flags.options.headless, flags.offline),
        other => panic!("not a launch: {other:?}"),
    };

    assert_eq!(
        headless("launch main --headless"),
        (Some(HeadlessMode::WithoutRendering), false)
    );
    assert_eq!(
        headless("launch main --headless --offline"),
        (Some(HeadlessMode::WithoutRendering), true)
    );
    assert_eq!(
        headless("launch main --headless offscreen --offline"),
        (Some(HeadlessMode::Offscreen), true)
    );
    assert_eq!(
        headless("launch main --headless full-rate"),
        (Some(HeadlessMode::FullRate), false)
    );
    assert!(parse_err("launch main --headless --headless offscreen").contains("duplicate"));
    assert!(parse_err("launch main --headless window").contains("unknown launch flag"));
}

#[test]
fn suggests_the_headless_mode_together_with_the_remaining_flags() {
    let after_headless = suggest("launch main --headless ");

    assert!(after_headless.contains(&"offscreen".to_owned()));
    assert!(after_headless.contains(&"full-rate".to_owned()));
    assert!(after_headless.contains(&"--offline".to_owned()));
    assert!(!after_headless.contains(&"--headless".to_owned()));
    for line in [
        "launch main --headless offscreen --",
        "launch main --headless full-rate --",
        "launch main --headless --offline --",
    ] {
        let remaining = suggest(line);
        assert!(!remaining.contains(&"--headless".to_owned()), "{line}");
        assert!(remaining.contains(&"--player".to_owned()), "{line}");
    }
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

#[cfg(unix)]
#[test]
fn a_headless_game_that_really_starts_has_a_console() {
    let flags = |line| match parse(line) {
        Action::Launch { flags, .. } => flags,
        other => panic!("not a launch: {other:?}"),
    };

    assert!(flags("launch main --headless").has_console());
    assert!(flags("launch main --headless offscreen --json").has_console());
    assert!(!flags("launch main --headless --dry-run").has_console());
    assert!(!flags("launch main").has_console());
    assert!(parse_err("launch main --headless --console").contains("unknown launch flag"));
}

#[cfg(unix)]
#[test]
fn json_and_the_console_reserve_stdout() {
    let reserves_stdout = |line, json| match parse(line) {
        Action::Launch { flags, .. } => flags.reserves_stdout(json),
        other => panic!("not a launch: {other:?}"),
    };

    assert!(!reserves_stdout("launch main", false));
    assert!(reserves_stdout("launch main", true));
    assert!(reserves_stdout("launch main --headless", false));
}

fn flags(line: &str) -> LaunchFlags {
    match parse(line) {
        Action::Launch { flags, .. } => flags,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_time_limit_has_a_unit() {
    let limit = |raw: &str| flags(&format!("launch main --time-limit {raw}")).time_limit;

    assert_eq!(limit("90s"), Some(Duration::from_secs(90)));
    assert_eq!(limit("10m"), Some(Duration::from_secs(600)));
    assert_eq!(limit("2h"), Some(Duration::from_secs(7_200)));
    for invalid in ["90", "0s", "-1s", "s", "1d", "é", "18446744073709551615h"] {
        assert!(
            parse_err(&format!("launch main --time-limit {invalid}"))
                .contains("expected a time such as 90s, 10m or 1h"),
            "{invalid}"
        );
    }
}

#[test]
fn a_client_replaces_the_player() {
    assert_eq!(
        flags("launch main --client Alice").client.as_deref(),
        Some("Alice")
    );
    assert!(
        parse_err("launch main --client Alice --player Bob").contains("cannot be used together")
    );
    let left = suggest("launch main --client Alice --time-limit 5m ");
    for used in ["--client", "--player", "--time-limit"] {
        assert!(!left.contains(&used.to_owned()), "{used}");
    }
}

#[test]
fn flags_that_need_a_client_are_named() {
    for (line, expected) in [
        ("launch main --client Alice", Some("--client")),
        ("launch main --player Alice", Some("--player")),
        ("launch main --headless", Some("--headless")),
        ("launch main --no-demo", Some("--demo")),
        (
            "launch main --json --offline --time-limit 5m --jvm-arg -Da=b --env A=B",
            None,
        ),
    ] {
        assert_eq!(flags(line).for_clients_only(), expected, "{line}");
    }
}

#[test]
fn launch_client_suggests_existing_clients_and_run_client_does_not_panic() {
    use kiri_core::{client, instance::Instance, registry::instance::InstanceRegistry};
    use kiri_registry::PersistedRegistry;

    let data_home = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-launch-client-suggest");
    let _ = std::fs::remove_dir_all(&data_home);
    let paths = Paths::new(data_home);
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let instance = Instance::new("main", "1.20.1");
    registry.add(instance.clone()).unwrap();
    client::prepare_directory(&paths, &instance, "Bob").unwrap();
    client::prepare_directory(&paths, &instance, "Alice").unwrap();

    let candidates = Candidates::load(paths);
    let commands = command::build();
    let launch_items: Vec<String> = commands
        .suggest(&candidates, "launch main --client ", 21)
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    let run_items = commands
        .suggest(&candidates, "run 1.20.1 --client ", 20)
        .items;

    assert_eq!(launch_items, vec!["Alice", "Bob"]);
    assert!(run_items.is_empty());
}

#[test]
fn background_flag_parses_conflicts_with_time_limit_and_disables_console() {
    let parsed = flags("launch main --background --headless --client Alice");
    assert!(parsed.background);
    assert!(!parsed.has_console());
    assert_eq!(parsed.for_clients_only(), Some("--client"));
    assert_eq!(flags("launch main --background").for_clients_only(), None);

    assert!(parse_err("launch main --background --background").contains("duplicate"));
    assert!(
        parse_err("launch main --background --time-limit 5m").contains("cannot be used together")
    );

    let after_bg = suggest("launch main --background --");
    assert!(!after_bg.contains(&"--background".to_owned()));
    assert!(!after_bg.contains(&"--time-limit".to_owned()));

    let after_limit = suggest("launch main --time-limit 5m --");
    assert!(!after_limit.contains(&"--background".to_owned()));
    assert!(!after_limit.contains(&"--time-limit".to_owned()));
}
