mod common;

#[path = "command/account.rs"]
mod account;
#[path = "command/action.rs"]
mod action;
#[path = "command/backup.rs"]
mod backup;
#[path = "command/candidates.rs"]
mod candidates;
#[path = "command/client.rs"]
mod client;
#[path = "command/config_file.rs"]
mod config_file;
#[path = "command/confirm.rs"]
mod confirm;
#[path = "command/content.rs"]
mod content;
#[path = "command/game_file.rs"]
mod game_file;
#[path = "command/install.rs"]
mod install;
#[path = "command/instance.rs"]
mod instance;
#[path = "command/java.rs"]
mod java;
#[cfg(unix)]
#[path = "command/launch.rs"]
mod launch;
#[path = "command/launch_flags.rs"]
mod launch_flags;
#[path = "command/launch_info.rs"]
mod launch_info;
#[path = "command/listed.rs"]
mod listed;
#[path = "command/loader_tag.rs"]
mod loader_tag;
#[path = "command/login.rs"]
mod login;
#[path = "command/modpack.rs"]
mod modpack;
#[path = "command/open.rs"]
mod open;
#[path = "command/options.rs"]
mod options;
#[path = "command/other_launcher.rs"]
mod other_launcher;
#[path = "command/path_complete.rs"]
mod path_complete;
#[path = "command/process.rs"]
mod process;
#[path = "command/registry.rs"]
mod registry;
#[path = "command/server.rs"]
mod server;
#[path = "command/sync.rs"]
mod sync;
#[path = "command/theme.rs"]
mod theme;
#[path = "command/version_row.rs"]
mod version_row;
#[path = "command/world.rs"]
mod world;

use std::fs;

use kiri_cli::{
    command::action::{
        AccountAction, Action, EnvEdit, InstanceAction, InstanceAdd, InstanceSetting, JavaAction,
        KindFilter, LoaderChoice, LoaderKindArg, LoginAction, RegistryAction, ThemeAction,
    },
    command::candidates::{AccountCandidate, Candidates, JavaPathCandidate, RuntimeCandidate},
    command::launch_flags::LaunchFlags,
    command::{build, parse},
};
use kiri_core::{instance::Instance, paths::Paths};
use kiri_meta::{loader::Loader, side::Side};

fn candidates() -> Candidates {
    let mut candidates = Candidates::empty(Paths::new("/nowhere"));
    candidates.versions = ["1.20.1", "1.20", "1.19.4", "24w14a"]
        .map(str::to_owned)
        .to_vec();
    candidates.instances = vec![
        Instance {
            loader: Some(Loader::fabric("0.16.9")),
            ..Instance::new("main", "1.20.1")
        },
        Instance::new("play", "1.19.4"),
    ];
    candidates.accounts = vec![
        AccountCandidate {
            name: "Alex".to_owned(),
            kind: "microsoft",
        },
        AccountCandidate {
            name: "Steve".to_owned(),
            kind: "offline",
        },
    ];
    candidates
}

fn action(input: &str) -> Action {
    parse(&build(), &candidates(), input).unwrap()
}

fn error(input: &str) -> String {
    parse(&build(), &candidates(), input).unwrap_err()
}

fn suggested(input: &str) -> Vec<String> {
    build()
        .suggest(&candidates(), input, input.len())
        .items
        .into_iter()
        .map(|item| item.text)
        .collect()
}

fn expected(input: &str) -> Vec<String> {
    build()
        .suggest(&candidates(), input, input.len())
        .expected
        .into_iter()
        .map(|expected| expected.label)
        .collect()
}

fn adding(name: &str, version: Option<&str>, loader: LoaderChoice) -> Action {
    Action::Instance(InstanceAction::Registry(RegistryAction::Add(InstanceAdd {
        name: name.to_owned(),
        version: version.map(str::to_owned),
        loader,
        side: Side::Client,
    })))
}

fn editing(setting: InstanceSetting) -> Action {
    Action::Instance(InstanceAction::Edit {
        instance: "main".to_owned(),
        setting: Some(setting),
    })
}

#[test]
fn versions_default_to_releases_and_take_a_filter() {
    assert_eq!(action("versions"), Action::Versions(KindFilter::Release));
    assert_eq!(
        action("versions snapshot"),
        Action::Versions(KindFilter::Snapshot)
    );
    assert_eq!(action("versions all"), Action::Versions(KindFilter::All));
}

#[test]
fn an_unknown_filter_is_reported_with_its_position() {
    assert_eq!(
        error("versions nightly"),
        "Incorrect argument for command at position 9: versions <--[HERE]"
    );
}

#[test]
fn loaders_take_a_kind_and_an_optional_version() {
    assert_eq!(
        action("loaders fabric"),
        Action::Loaders {
            kind: LoaderKindArg::Fabric,
            version: None
        }
    );
    assert_eq!(
        action("loaders forge 1.20.1"),
        Action::Loaders {
            kind: LoaderKindArg::Forge,
            version: Some("1.20.1".to_owned())
        }
    );
    assert_eq!(
        action("loaders quilt 1.21.1"),
        Action::Loaders {
            kind: LoaderKindArg::Quilt,
            version: Some("1.21.1".to_owned())
        }
    );
    assert_eq!(
        action("loaders neoforge"),
        Action::Loaders {
            kind: LoaderKindArg::NeoForge,
            version: None
        }
    );
    assert_eq!(
        action("loaders paper 1.21.4"),
        Action::Loaders {
            kind: LoaderKindArg::Paper,
            version: Some("1.21.4".to_owned())
        }
    );
}

#[test]
fn run_takes_an_optional_version_and_launch_flags() {
    assert_eq!(
        action("run"),
        Action::Run {
            version: None,
            flags: LaunchFlags::default(),
        }
    );
    assert_eq!(
        action("run 1.20.1"),
        Action::Run {
            version: Some("1.20.1".to_owned()),
            flags: LaunchFlags::default(),
        }
    );
    assert_eq!(
        action("run 1.20.1 --demo --resolution auto --dry-run"),
        Action::Run {
            version: Some("1.20.1".to_owned()),
            flags: LaunchFlags {
                dry_run: true,
                options: kiri_core::launch::LaunchOptions {
                    demo: Some(true),
                    resolution: Some(kiri_core::launch::ResolutionOverride::Auto),
                    ..Default::default()
                },
                ..LaunchFlags::default()
            },
        }
    );
}

#[test]
fn launch_takes_an_instance_and_prefixed_flags() {
    assert_eq!(
        action("launch main"),
        Action::Launch {
            instance: "main".to_owned(),
            flags: LaunchFlags::default(),
        }
    );
    assert_eq!(
        action("launch main --dry-run"),
        Action::Launch {
            instance: "main".to_owned(),
            flags: LaunchFlags {
                dry_run: true,
                ..LaunchFlags::default()
            },
        }
    );
    assert_eq!(
        action("launch main --resolution 1280 720 --multiplayer play.example.com --dry-run"),
        Action::Launch {
            instance: "main".to_owned(),
            flags: LaunchFlags {
                dry_run: true,
                options: kiri_core::launch::LaunchOptions {
                    resolution: Some(kiri_core::launch::ResolutionOverride::Custom(
                        kiri_core::instance::Resolution {
                            width: 1280,
                            height: 720,
                        },
                    )),
                    quick_play: Some(kiri_core::instance::QuickPlay::Multiplayer(
                        "play.example.com".to_owned(),
                    )),
                    ..Default::default()
                },
                ..LaunchFlags::default()
            },
        }
    );
    assert!(error("launch main dry-run").contains("unknown launch flag"));
    assert!(error("launch").contains("Incomplete command"));
}

#[test]
fn instance_add_grows_from_a_name_to_a_loader_version() {
    assert_eq!(
        action("instance add main"),
        adding("main", None, LoaderChoice::Vanilla)
    );
    assert_eq!(
        action("instance add main 1.20.1"),
        adding("main", Some("1.20.1"), LoaderChoice::Vanilla)
    );
    assert_eq!(
        action("instance add main 1.20.1 fabric"),
        adding("main", Some("1.20.1"), LoaderChoice::Fabric(None))
    );
    assert_eq!(
        action("instance add main 1.20.1 forge 47.2.0"),
        adding(
            "main",
            Some("1.20.1"),
            LoaderChoice::Forge(Some("47.2.0".to_owned()))
        )
    );
    assert_eq!(
        action("instance add main 1.21.1 quilt"),
        adding("main", Some("1.21.1"), LoaderChoice::Quilt(None))
    );
    assert_eq!(
        action("instance add main 1.21.1 quilt 0.27.1"),
        adding(
            "main",
            Some("1.21.1"),
            LoaderChoice::Quilt(Some("0.27.1".to_owned()))
        )
    );
    assert_eq!(
        action("instance add main 1.21.1 neoforge"),
        adding("main", Some("1.21.1"), LoaderChoice::NeoForge(None))
    );
    assert_eq!(
        action("instance add main 1.21.1 neoforge 21.1.72"),
        adding(
            "main",
            Some("1.21.1"),
            LoaderChoice::NeoForge(Some("21.1.72".to_owned()))
        )
    );
    assert_eq!(
        action("instance edit main loader quilt 0.27.1"),
        editing(InstanceSetting::Loader(LoaderChoice::Quilt(Some(
            "0.27.1".to_owned()
        ))))
    );
    assert_eq!(
        action("instance edit main loader neoforge"),
        editing(InstanceSetting::Loader(LoaderChoice::NeoForge(None)))
    );
}

#[test]
fn instance_add_keeps_a_quoted_name_together() {
    assert_eq!(
        action("instance add \"my world\" 1.20.1"),
        adding("my world", Some("1.20.1"), LoaderChoice::Vanilla)
    );
}

#[test]
fn instance_edit_without_a_setting_shows_them() {
    assert_eq!(
        action("instance edit main"),
        Action::Instance(InstanceAction::Edit {
            instance: "main".to_owned(),
            setting: None
        })
    );
}

#[test]
fn instance_duplicate_parses_and_suggests_source_instances() {
    assert_eq!(
        action("instance duplicate main copy"),
        Action::Instance(InstanceAction::Duplicate {
            source: "main".to_owned(),
            name: "copy".to_owned(),
        })
    );
    assert_eq!(suggested("instance duplicate "), ["main", "play"]);
    assert_eq!(expected("instance duplicate main "), ["<name>"]);
}

#[test]
fn instance_edit_renames() {
    assert_eq!(
        action("instance edit main name survival"),
        editing(InstanceSetting::Name("survival".to_owned()))
    );
    assert_eq!(
        action("instance edit main rename survival"),
        editing(InstanceSetting::Name("survival".to_owned()))
    );
    assert_eq!(expected("instance edit main name "), ["<name>"]);
}

#[test]
fn instance_edit_describes() {
    assert_eq!(
        action("instance edit main description for the \"rainy days\""),
        editing(InstanceSetting::Description(Some(
            "for the rainy days".to_owned()
        )))
    );
    assert_eq!(
        action("instance edit main description default"),
        editing(InstanceSetting::Description(None))
    );
}

#[test]
fn instance_edit_changes_version_and_loader() {
    assert_eq!(
        action("instance edit main version 1.19.4"),
        editing(InstanceSetting::Version("1.19.4".to_owned()))
    );
    assert_eq!(
        action("instance edit main loader vanilla"),
        editing(InstanceSetting::Loader(LoaderChoice::Vanilla))
    );
    assert_eq!(
        action("instance edit main loader fabric 0.16.9"),
        editing(InstanceSetting::Loader(LoaderChoice::Fabric(Some(
            "0.16.9".to_owned()
        ))))
    );
}

#[test]
fn instance_edit_sets_or_clears_memory_java_and_jvm_arguments() {
    assert_eq!(
        action("instance edit main memory 2048"),
        editing(InstanceSetting::Memory(Some(2048)))
    );
    assert_eq!(
        action("instance edit main memory default"),
        editing(InstanceSetting::Memory(None))
    );
    assert_eq!(
        action("instance edit main java /opt/java"),
        editing(InstanceSetting::Java(Some("/opt/java".into())))
    );
    assert_eq!(
        action("instance edit main java default"),
        editing(InstanceSetting::Java(None))
    );
    assert_eq!(
        action("instance edit main jvm-args \"-Dfoo=bar baz\" -XX:+UseZGC"),
        editing(InstanceSetting::JvmArgs(vec![
            "-Dfoo=bar baz".to_owned(),
            "-XX:+UseZGC".to_owned()
        ]))
    );
    assert_eq!(
        action("instance edit main jvm-args default"),
        editing(InstanceSetting::JvmArgs(Vec::new()))
    );
}

#[test]
fn instance_edit_sets_or_clears_wrapper_and_env() {
    assert_eq!(
        action("instance edit main wrapper gamemoderun mangohud"),
        editing(InstanceSetting::Wrapper(vec![
            "gamemoderun".to_owned(),
            "mangohud".to_owned()
        ]))
    );
    assert_eq!(
        action("instance edit main wrapper default"),
        editing(InstanceSetting::Wrapper(Vec::new()))
    );
    assert!(error("instance edit main wrapper \"\"").contains("wrapper command cannot be empty"));
    assert_eq!(
        action("instance edit main env DRI_PRIME=1 GREETING=\"hello world\" EMPTY="),
        editing(InstanceSetting::Env(EnvEdit::Set(vec![
            ("DRI_PRIME".to_owned(), "1".to_owned()),
            ("GREETING".to_owned(), "hello world".to_owned()),
            ("EMPTY".to_owned(), String::new()),
        ])))
    );
    assert_eq!(
        action("instance edit main env unset DRI_PRIME"),
        editing(InstanceSetting::Env(EnvEdit::Remove(
            "DRI_PRIME".to_owned()
        )))
    );
    assert_eq!(
        action("instance edit main env default"),
        editing(InstanceSetting::Env(EnvEdit::Clear))
    );
    assert!(error("instance edit main env FOO").contains("expected KEY=VALUE"));
    assert!(error("instance edit main env =1").contains("name cannot be empty"));
}

#[test]
fn env_unset_suggests_the_instances_configured_env_keys() {
    let mut candidates = candidates();
    candidates.instances[0].env = std::collections::BTreeMap::from([
        ("DRI_PRIME".to_owned(), "1".to_owned()),
        ("MANGOHUD".to_owned(), "1".to_owned()),
    ]);
    let commands = build();

    let completion = commands.suggest(&candidates, "instance edit main env unset ", 29);
    let items: Vec<_> = completion
        .items
        .iter()
        .map(|item| item.text.as_str())
        .collect();
    assert_eq!(items, vec!["DRI_PRIME", "MANGOHUD"]);
}

#[test]
fn memory_must_be_a_number() {
    assert!(error("instance edit main memory lots").contains("Expected a number, found 'lots'"));
}

#[test]
fn a_bare_registry_command_lists() {
    assert_eq!(
        action("instance"),
        Action::Instance(InstanceAction::Registry(RegistryAction::List))
    );
    assert_eq!(
        action("account"),
        Action::Account(AccountAction::Registry(RegistryAction::List))
    );
}

#[test]
fn removing_and_clearing_can_skip_the_confirmation() {
    assert_eq!(
        action("instance remove main --yes"),
        Action::Instance(InstanceAction::Registry(RegistryAction::Remove {
            name: "main".to_owned(),
            yes: true
        }))
    );
    assert_eq!(
        action("instance clear"),
        Action::Instance(InstanceAction::Registry(RegistryAction::Clear {
            yes: false
        }))
    );
    assert_eq!(
        action("account clear --yes"),
        Action::Account(AccountAction::Registry(RegistryAction::Clear { yes: true }))
    );
}

#[test]
fn account_add_takes_no_arguments() {
    assert_eq!(
        action("account add"),
        Action::Account(AccountAction::Registry(RegistryAction::Add(())))
    );
    assert!(parse(&build(), &candidates(), "account add Steve").is_err());
}

#[test]
fn account_refresh_takes_an_optional_account() {
    assert_eq!(
        action("account refresh"),
        Action::Account(AccountAction::Refresh(None))
    );
    assert_eq!(
        action("account refresh Alex"),
        Action::Account(AccountAction::Refresh(Some("Alex".to_owned())))
    );
}

#[test]
fn login_shows_goes_offline_or_picks_an_account() {
    assert_eq!(action("login"), Action::Login(LoginAction::Show));
    assert_eq!(action("login offline"), Action::Login(LoginAction::Offline));
    assert_eq!(
        action("login steve"),
        Action::Login(LoginAction::Account("steve".to_owned()))
    );
}

#[test]
fn the_shell_built_ins_parse() {
    assert_eq!(action("clear"), Action::Clear);
    assert_eq!(action("exit"), Action::Exit);
}

#[test]
fn a_help_flag_prints_the_help_of_what_precedes_it() {
    let Action::Help(overview) = action("--help") else {
        panic!("expected help");
    };
    let Action::Help(add) = action("instance add --help") else {
        panic!("expected help");
    };

    assert!(overview.to_string().contains("versions"));
    assert!(add.to_string().contains("Create an instance"));
}

#[test]
fn the_help_command_explains_a_command() {
    let Action::Help(overview) = action("help") else {
        panic!("expected help");
    };
    let Action::Help(launch) = action("help launch") else {
        panic!("expected help");
    };

    assert!(overview.to_string().contains("instance"));
    assert!(launch.to_string().contains("Launch an instance"));
}

#[test]
fn an_unknown_command_is_reported() {
    assert_eq!(error("bogus"), "Unknown command at position 0: <--[HERE]");
}

#[test]
fn commands_are_suggested_with_the_shell_built_ins() {
    let commands = suggested("");

    for expected in [
        "versions", "instance", "account", "login", "theme", "help", "clear", "exit",
    ] {
        assert!(
            commands.iter().any(|command| command == expected),
            "{expected}"
        );
    }
}

#[test]
fn versions_are_suggested_in_the_order_of_the_candidates() {
    assert_eq!(suggested("run 1."), ["1.20.1", "1.20", "1.19.4"]);
}

#[test]
fn instances_and_accounts_are_suggested_with_a_description() {
    let completion = build().suggest(&candidates(), "launch ", 7);
    let described: Vec<_> = completion
        .items
        .iter()
        .map(|item| (item.text.as_str(), item.description.as_deref()))
        .collect();
    let accounts = build().suggest(&candidates(), "login ", 6);

    assert_eq!(
        described,
        [
            ("main", Some("1.20.1 · fabric 0.16.9")),
            ("play", Some("1.19.4 · vanilla"))
        ]
    );
    assert!(
        accounts.items.iter().any(|item| {
            item.text == "Alex" && item.description.as_deref() == Some("microsoft")
        })
    );
}

#[test]
fn free_text_arguments_are_hinted_instead_of_completed() {
    assert_eq!(expected("instance add "), ["<name>"]);
    assert_eq!(expected("instance edit main memory "), ["<mib>"]);
    assert!(suggested("instance edit main java ").contains(&"Cargo.toml".to_owned()));
}

#[test]
fn java_commands_parse_aliases_and_suggest_candidates() {
    assert_eq!(action("java list"), Action::Java(JavaAction::List));
    assert_eq!(action("runtime ls"), Action::Java(JavaAction::List));
    assert_eq!(
        action("runtimes available"),
        Action::Java(JavaAction::Available)
    );
    assert_eq!(action("java avail"), Action::Java(JavaAction::Available));
    assert_eq!(
        action("java install 21"),
        Action::Java(JavaAction::Install {
            target: "21".to_owned()
        })
    );
    assert_eq!(
        action("java i java-runtime-delta"),
        Action::Java(JavaAction::Install {
            target: "java-runtime-delta".to_owned()
        })
    );
    assert_eq!(
        action("java remove java-runtime-delta"),
        Action::Java(JavaAction::Remove {
            component: "java-runtime-delta".to_owned(),
            yes: false
        })
    );
    assert_eq!(
        action("java rm java-runtime-delta -y"),
        Action::Java(JavaAction::Remove {
            component: "java-runtime-delta".to_owned(),
            yes: true
        })
    );
    assert_eq!(
        action("java uninstall jre-legacy --yes"),
        Action::Java(JavaAction::Remove {
            component: "jre-legacy".to_owned(),
            yes: true
        })
    );
    assert_eq!(
        action("java prune"),
        Action::Java(JavaAction::Prune { yes: false })
    );
    assert_eq!(
        action("java prune --yes"),
        Action::Java(JavaAction::Prune { yes: true })
    );
    assert_eq!(
        action("java check"),
        Action::Java(JavaAction::Check { instance: None })
    );
    assert_eq!(
        action("java check main"),
        Action::Java(JavaAction::Check {
            instance: Some("main".to_owned())
        })
    );

    let mut populated = candidates();
    populated.installed_runtimes = vec!["java-runtime-delta".to_owned()];
    populated.available_runtimes = vec![
        RuntimeCandidate {
            component: "java-runtime-delta".to_owned(),
            version: Some("21.0.13".to_owned()),
            major_version: Some(21),
        },
        RuntimeCandidate {
            component: "java-runtime-gamma".to_owned(),
            version: Some("17.0.15".to_owned()),
            major_version: Some(17),
        },
    ];
    populated.java_paths = vec![JavaPathCandidate {
        path: "/opt/jdk-21/bin/java".to_owned(),
        description: "managed · java-runtime-delta (21.0.13)".to_owned(),
    }];
    let commands = build();
    let suggest_with = |input: &str| -> Vec<String> {
        commands
            .suggest(&populated, input, input.len())
            .items
            .into_iter()
            .map(|item| item.text)
            .collect()
    };

    assert_eq!(
        suggest_with("java install "),
        vec!["java-runtime-delta", "java-runtime-gamma", "21", "17"]
    );
    assert_eq!(suggest_with("java remove "), vec!["java-runtime-delta"]);
    assert_eq!(suggest_with("java check "), vec!["main", "play"]);

    let java_path_suggestions = suggest_with("instance edit main java ");
    assert_eq!(java_path_suggestions[0], "default");
    assert_eq!(java_path_suggestions[1], "/opt/jdk-21/bin/java");
    assert!(java_path_suggestions.contains(&"Cargo.toml".to_owned()));
}

#[test]
fn the_filter_flag_is_suggested_for_a_dash() {
    assert!(suggested("instance remove main -").contains(&"--yes".to_owned()));
}

#[test]
fn help_suggests_the_commands_it_can_explain() {
    assert!(suggested("help inst").contains(&"instance".to_owned()));
    assert!(suggested("help instance a").contains(&"add".to_owned()));
}

#[test]
fn loader_versions_come_from_the_cache_of_the_instances_minecraft_version() {
    let data_home =
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cli-commands-loaders");
    let _ = fs::remove_dir_all(&data_home);
    fs::create_dir_all(data_home.join("cache")).unwrap();
    fs::write(
        data_home.join("cache/fabric_loaders_1.20.1.json"),
        r#"[{"loader": {"version": "0.16.9", "stable": true}}, {"loader": {"version": "0.17.0-beta", "stable": false}}]"#,
    )
    .unwrap();
    let mut candidates = candidates();
    candidates.paths = Paths::new(&data_home);
    let commands = build();

    let edit = commands.suggest(&candidates, "instance edit main loader fabric ", 33);
    let add = commands.suggest(&candidates, "instance add x 1.20.1 fabric ", 29);
    let other = commands.suggest(&candidates, "instance edit play loader fabric ", 33);

    let texts = |completion: &kiri_command::Completion| {
        completion
            .items
            .iter()
            .map(|item| (item.text.clone(), item.description.clone()))
            .collect::<Vec<_>>()
    };
    let expected = vec![
        ("0.16.9".to_owned(), Some("stable".to_owned())),
        ("0.17.0-beta".to_owned(), None),
    ];
    assert_eq!(texts(&edit), expected);
    assert_eq!(texts(&add), expected);
    assert!(other.items.is_empty());

    fs::write(
        data_home.join("cache/quilt_loaders_1.20.1.json"),
        r#"[{"loader": {"version": "0.27.1"}}, {"loader": {"version": "0.28.0-beta.1"}}]"#,
    )
    .unwrap();
    let quilt_edit = commands.suggest(&candidates, "instance edit main loader quilt ", 32);
    assert_eq!(
        texts(&quilt_edit),
        vec![
            ("0.27.1".to_owned(), Some("stable".to_owned())),
            ("0.28.0-beta.1".to_owned(), None),
        ]
    );

    fs::write(
        data_home.join("cache/neoforge_maven_metadata.xml"),
        "<metadata><versioning><versions><version>20.1.5-beta</version><version>20.1.4</version></versions></versioning></metadata>",
    )
    .unwrap();
    let neoforge_edit = commands.suggest(&candidates, "instance edit main loader neoforge ", 35);
    assert_eq!(
        texts(&neoforge_edit),
        vec![
            ("20.1.5-beta".to_owned(), None),
            ("20.1.4".to_owned(), Some("stable".to_owned())),
        ]
    );
}

#[test]
fn theme_shows_lists_or_sets_a_theme() {
    assert_eq!(action("theme"), Action::Theme(ThemeAction::Show));
    assert_eq!(action("theme list"), Action::Theme(ThemeAction::List));
    assert_eq!(
        action("theme catppuccin-mocha"),
        Action::Theme(ThemeAction::Set("catppuccin-mocha".to_owned()))
    );
}

#[test]
fn instance_export_and_import_parse_optional_arguments() {
    assert_eq!(
        action("instance export main"),
        Action::Instance(InstanceAction::Export {
            instance: "main".to_owned(),
            output: None,
        })
    );
    assert_eq!(
        action("instance export main backup.zip"),
        Action::Instance(InstanceAction::Export {
            instance: "main".to_owned(),
            output: Some("backup.zip".into()),
        })
    );
    assert_eq!(
        action("instance import backup.zip"),
        Action::Instance(InstanceAction::Import {
            file: "backup.zip".into(),
            name: None,
        })
    );
    assert_eq!(
        action("instance import backup.zip restored"),
        Action::Instance(InstanceAction::Import {
            file: "backup.zip".into(),
            name: Some("restored".to_owned()),
        })
    );
}

#[test]
fn instance_migrate_parses_loaders_and_flags() {
    assert_eq!(
        action("instance migrate surv 1.21.1"),
        Action::Instance(InstanceAction::Migrate {
            instance: "surv".to_owned(),
            version: "1.21.1".to_owned(),
            loader: None,
            to: None,
            dry_run: false,
            backup: false,
            remove_incompatible: false,
        })
    );
    assert_eq!(
        action("instance migrate surv 1.21.1 vanilla --dry-run"),
        Action::Instance(InstanceAction::Migrate {
            instance: "surv".to_owned(),
            version: "1.21.1".to_owned(),
            loader: Some(LoaderChoice::Vanilla),
            to: None,
            dry_run: true,
            backup: false,
            remove_incompatible: false,
        })
    );
    assert_eq!(
        action("instance migrate surv 1.21.1 fabric --to surv-21 --backup --remove-incompatible"),
        Action::Instance(InstanceAction::Migrate {
            instance: "surv".to_owned(),
            version: "1.21.1".to_owned(),
            loader: Some(LoaderChoice::Fabric(None)),
            to: Some("surv-21".to_owned()),
            dry_run: false,
            backup: true,
            remove_incompatible: true,
        })
    );
    assert_eq!(
        action("instance migrate surv 1.21.1 fabric 0.16.0 --dry-run"),
        Action::Instance(InstanceAction::Migrate {
            instance: "surv".to_owned(),
            version: "1.21.1".to_owned(),
            loader: Some(LoaderChoice::Fabric(Some("0.16.0".to_owned()))),
            to: None,
            dry_run: true,
            backup: false,
            remove_incompatible: false,
        })
    );
    let commands = build();
    let candidates = Candidates::empty(Paths::new(
        std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("migrate-empty"),
    ));
    assert!(
        parse(
            &commands,
            &candidates,
            "instance migrate surv 1.21.1 --dry-run --dry-run"
        )
        .is_err()
    );
    assert!(parse(&commands, &candidates, "instance migrate surv 1.21.1 --to").is_err());
    assert!(
        parse(
            &commands,
            &candidates,
            "instance migrate surv 1.21.1 --unknown"
        )
        .is_err()
    );
}

#[test]
fn instance_migrate_suggests_loaders_versions_and_remaining_flags() {
    let data_home = std::path::PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("migrate-suggest");
    let _ = fs::remove_dir_all(&data_home);
    fs::create_dir_all(data_home.join("cache")).unwrap();
    fs::write(
        data_home.join("cache/fabric_loaders_1.21.1.json"),
        r#"[
            {"loader":{"version":"0.16.10","stable":true}},
            {"loader":{"version":"0.16.9","stable":false}}
        ]"#,
    )
    .unwrap();
    let candidates = Candidates::load(Paths::new(data_home));
    let commands = build();

    let after_version = commands.suggest(&candidates, "instance migrate surv 1.21.1 ", 29);
    let after_version_names: Vec<String> = after_version
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    for expected in [
        "vanilla",
        "fabric",
        "forge",
        "quilt",
        "neoforge",
        "--to",
        "--dry-run",
        "--backup",
        "--remove-incompatible",
    ] {
        assert!(
            after_version_names.contains(&expected.to_owned()),
            "missing {expected} in {after_version_names:?}"
        );
    }

    let after_fabric = commands.suggest(&candidates, "instance migrate surv 1.21.1 fabric ", 36);
    let after_fabric_names: Vec<String> = after_fabric
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert!(after_fabric_names.contains(&"0.16.10".to_owned()));
    assert!(after_fabric_names.contains(&"0.16.9".to_owned()));
    assert!(after_fabric_names.contains(&"--dry-run".to_owned()));

    let after_dry_run =
        commands.suggest(&candidates, "instance migrate surv 1.21.1 --dry-run ", 39);
    let after_dry_run_names: Vec<String> = after_dry_run
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert!(!after_dry_run_names.contains(&"--dry-run".to_owned()));
    assert!(after_dry_run_names.contains(&"--to".to_owned()));
    assert!(after_dry_run_names.contains(&"--backup".to_owned()));
    assert!(after_dry_run_names.contains(&"--remove-incompatible".to_owned()));
}

#[test]
fn command_shortcuts_parse_to_the_same_actions() {
    assert_eq!(action("ver"), action("versions"));
    assert_eq!(action("ver rel"), action("versions release"));
    assert_eq!(action("ver snap"), action("versions snapshot"));
    assert_eq!(
        action("loaders neo 1.21.1"),
        action("loaders neoforge 1.21.1")
    );
    assert_eq!(action("r 1.20.1"), action("run 1.20.1"));
    assert_eq!(action("play main"), action("launch main"));
    assert_eq!(action("i ls"), action("instance list"));
    assert_eq!(
        action("inst cp main copy"),
        action("instance duplicate main copy")
    );
    assert_eq!(action("i rm main -y"), action("instance remove main --yes"));
    assert_eq!(
        action("i mv surv 1.21.1 neo"),
        action("instance migrate surv 1.21.1 neoforge")
    );
    assert_eq!(
        action("i set main mem 2048"),
        action("instance edit main memory 2048")
    );
    assert_eq!(
        action("i set main env rm DRI_PRIME"),
        action("instance edit main env unset DRI_PRIME")
    );
    assert_eq!(action("acc ls"), action("account list"));
    assert_eq!(action("acc new"), action("account add"));
    assert_eq!(
        action("acc rm Alex -y"),
        action("account remove Alex --yes")
    );
    assert_eq!(action("mods ls main"), action("mod list main"));
    assert_eq!(action("m i main sodium"), action("mod install main sodium"));
    assert_eq!(action("m up main"), action("mod update main"));
    assert_eq!(action("m on main sodium"), action("mod enable main sodium"));
    assert_eq!(
        action("m off main sodium"),
        action("mod disable main sodium")
    );
    assert_eq!(action("m rm main sodium"), action("mod remove main sodium"));
    assert_eq!(action("mp s cobblemon"), action("modpack search cobblemon"));
    assert_eq!(
        action("pack i cobblemon"),
        action("modpack install cobblemon")
    );
    assert_eq!(action("bak w ls main"), action("backup world list main"));
    assert_eq!(
        action("bak cfg new main"),
        action("backup config create main")
    );
    assert_eq!(action("theme ls"), action("theme list"));
    assert_eq!(action("?"), action("help"));
    assert_eq!(action("? i ls"), action("help instance list"));
    assert_eq!(action("cls"), action("clear"));
    assert_eq!(action("q"), action("exit"));
    assert_eq!(action("quit"), action("exit"));
}

#[test]
fn tab_completion_works_through_aliases_without_clutter() {
    assert_eq!(suggested("i rm "), ["main", "play"]);
    assert!(!suggested("i ").contains(&"ls".to_owned()));
    assert!(!suggested("i ").contains(&"rm".to_owned()));
    assert!(suggested("i rm").contains(&"rm".to_owned()));
}

#[test]
fn add_server_creates_a_server_with_an_optional_loader() {
    let server = |version: Option<&str>, loader| {
        Action::Instance(InstanceAction::Registry(RegistryAction::Add(InstanceAdd {
            name: "local".to_owned(),
            version: version.map(str::to_owned),
            loader,
            side: Side::Server,
        })))
    };

    assert_eq!(
        action("instance add-server local"),
        server(None, LoaderChoice::Vanilla)
    );
    assert_eq!(
        action("instance add-server local 1.20.1"),
        server(Some("1.20.1"), LoaderChoice::Vanilla)
    );
    assert_eq!(
        action("instance add-server local 1.20.1 fabric 0.16.9"),
        server(
            Some("1.20.1"),
            LoaderChoice::Fabric(Some("0.16.9".to_owned()))
        )
    );
    assert_eq!(
        action("instance add-server local 1.20.1 forge"),
        server(Some("1.20.1"), LoaderChoice::Forge(None))
    );
    assert_eq!(
        action("instance add-server local 1.21.1 neoforge 21.1.72"),
        server(
            Some("1.21.1"),
            LoaderChoice::NeoForge(Some("21.1.72".to_owned()))
        )
    );
    assert_eq!(
        action("instance add-server local 1.21.4 paper 123"),
        server(Some("1.21.4"), LoaderChoice::Paper(Some("123".to_owned())))
    );
    assert!(parse(&build(), &candidates(), "instance add client 1.21.4 paper").is_err());
}

#[test]
fn mask_json_flags_only_strips_unquoted_json_tokens() {
    use kiri_cli::command::mask_json_flags;

    assert_eq!(
        mask_json_flags("--json instance list"),
        (true, "       instance list".to_owned())
    );
    assert_eq!(
        mask_json_flags("mod search \"--json\""),
        (false, "mod search \"--json\"".to_owned())
    );
    assert_eq!(
        mask_json_flags("mod search '--json' --json"),
        (true, "mod search '--json'       ".to_owned())
    );
    assert_eq!(
        mask_json_flags("mod search \\--json"),
        (false, "mod search \\--json".to_owned())
    );
    assert_eq!(
        mask_json_flags("run \"--json"),
        (false, "run \"--json".to_owned())
    );
}

#[test]
fn parse_line_accepts_json_in_any_position_including_help_and_search() {
    use kiri_app::content::ContentPlace;
    use kiri_cli::command::{action::ContentAction, parse_line};
    use kiri_mods::content::ContentKind;

    let parsed = |input| parse_line(&build(), &candidates(), input).unwrap();

    assert_eq!(
        parsed("--json versions"),
        (Action::Versions(KindFilter::Release), true)
    );
    assert_eq!(
        parsed("instance --json list"),
        (
            Action::Instance(InstanceAction::Registry(RegistryAction::List)),
            true
        )
    );
    assert_eq!(
        parsed("mod search sodium --json"),
        (
            Action::Content(
                ContentPlace {
                    kind: ContentKind::Mod,
                    world: None,
                },
                ContentAction::Search {
                    query: "sodium".to_owned(),
                },
            ),
            true
        )
    );
    assert_eq!(
        parsed("mod search \"--json\""),
        (
            Action::Content(
                ContentPlace {
                    kind: ContentKind::Mod,
                    world: None,
                },
                ContentAction::Search {
                    query: "--json".to_owned(),
                },
            ),
            false
        )
    );
    assert!(matches!(parsed("--help --json"), (Action::Help(_), true)));
    assert!(matches!(
        parsed("help instance --json"),
        (Action::Help(_), true)
    ));
    assert_eq!(
        parsed("instance migrate main 1.20.1 --dry-run --json"),
        (
            Action::Instance(InstanceAction::Migrate {
                instance: "main".to_owned(),
                version: "1.20.1".to_owned(),
                loader: None,
                to: None,
                dry_run: true,
                backup: false,
                remove_incompatible: false,
            }),
            true
        )
    );
}
