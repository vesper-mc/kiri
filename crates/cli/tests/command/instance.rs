use crate::common::*;
use kiri_cli::{
    command::action::{EnvEdit, InstanceAction, InstanceAdd, InstanceSetting, LoaderChoice},
    command::install::StatusOutput,
    command::instance::{add, execute, settings, settings_styled},
    context::Context,
    theme::palettes,
};
use kiri_core::{paths::Paths, registry::instance::InstanceRegistry};
use kiri_meta::side::Side;
use kiri_registry::PersistedRegistry;

fn arguments(name: &str, version: Option<&str>) -> InstanceAdd {
    InstanceAdd {
        name: name.to_owned(),
        version: version.map(str::to_owned),
        loader: LoaderChoice::Vanilla,
        side: Side::Client,
    }
}

fn setup(test: &str) -> (Context, Paths) {
    let data_home = data_home_with_installable_version(test);
    let paths = Paths::new(data_home.join("kiri"));
    (Context::new(paths.clone()), paths)
}

#[tokio::test]
async fn adding_installs_the_version_and_registers_the_instance() {
    let (context, paths) = setup("cli-instance-command-add");
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    add(
        &context,
        &mut registry,
        arguments("main", Some("1.0")),
        StatusOutput::Stdout,
    )
    .await
    .unwrap();

    let instance = registry.entries().get("main").unwrap();
    assert_eq!(instance.version, "1.0");
    assert!(paths.version_jar("1.0").is_file());
}

#[tokio::test]
async fn an_unknown_version_leaves_no_instance_behind() {
    let (context, paths) = setup("cli-instance-command-unknown-version");
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    let error = add(
        &context,
        &mut registry,
        arguments("main", Some("9.9")),
        StatusOutput::Stdout,
    )
    .await
    .unwrap_err();

    assert!(error.to_string().starts_with("version not found: 9.9"));
    assert!(registry.entries().iter().next().is_none());
    assert!(!paths.instances().exists());
}

#[tokio::test]
async fn no_version_lists_the_latest_ones() {
    let (context, paths) = setup("cli-instance-command-no-version");
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    let error = add(
        &context,
        &mut registry,
        arguments("main", None),
        StatusOutput::Stdout,
    )
    .await
    .unwrap_err();

    assert!(error.to_string().starts_with("no version given"));
}

fn edit(name: &str, setting: InstanceSetting) -> InstanceAction {
    InstanceAction::Edit {
        instance: name.to_owned(),
        setting: Some(setting),
    }
}

async fn setup_with_instance(test: &str) -> (Context, Paths) {
    let (context, paths) = setup(test);
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    add(
        &context,
        &mut registry,
        arguments("main", Some("1.0")),
        StatusOutput::Stdout,
    )
    .await
    .unwrap();
    (context, paths)
}

#[tokio::test]
async fn edit_replaces_memory_java_and_jvm_arguments() {
    let (context, paths) = setup_with_instance("cli-instance-command-edit-settings").await;

    for setting in [
        InstanceSetting::Memory(Some(4096)),
        InstanceSetting::Java(Some("/opt/java".into())),
        InstanceSetting::JvmArgs(vec!["-Da".to_owned(), "-Db".to_owned()]),
    ] {
        execute(&context, edit("main", setting)).await.unwrap();
    }

    let instance = stored(&paths, "main");
    assert_eq!(instance.max_memory_mib, Some(4096));
    assert_eq!(instance.java_path, Some("/opt/java".into()));
    assert_eq!(instance.jvm_args, ["-Da", "-Db"]);
}

#[tokio::test]
async fn edit_to_the_defaults_clears_memory_java_and_jvm_arguments() {
    let (context, paths) = setup_with_instance("cli-instance-command-edit-defaults").await;
    for setting in [
        InstanceSetting::Memory(Some(4096)),
        InstanceSetting::Java(Some("/opt/java".into())),
        InstanceSetting::JvmArgs(vec!["-Da".to_owned()]),
    ] {
        execute(&context, edit("main", setting)).await.unwrap();
    }

    for setting in [
        InstanceSetting::Memory(None),
        InstanceSetting::Java(None),
        InstanceSetting::JvmArgs(Vec::new()),
    ] {
        execute(&context, edit("main", setting)).await.unwrap();
    }

    let instance = stored(&paths, "main");
    assert_eq!(instance.max_memory_mib, None);
    assert_eq!(instance.java_path, None);
    assert!(instance.jvm_args.is_empty());
}

#[tokio::test]
async fn edit_keeps_the_worlds() {
    let (context, paths) = setup_with_instance("cli-instance-command-edit-worlds").await;
    let world = paths
        .instance_game_dir(&stored(&paths, "main").id)
        .join("saves")
        .join("w.dat");
    std::fs::create_dir_all(world.parent().unwrap()).unwrap();
    std::fs::write(&world, "data").unwrap();

    execute(&context, edit("main", InstanceSetting::Memory(Some(512))))
        .await
        .unwrap();

    assert_eq!(std::fs::read_to_string(world).unwrap(), "data");
}

#[tokio::test]
async fn edit_of_an_unknown_instance_suggests_similar_ones() {
    let (context, _) = setup_with_instance("cli-instance-command-edit-unknown").await;

    let error = execute(&context, edit("mai", InstanceSetting::Memory(Some(1))))
        .await
        .unwrap_err();

    assert!(
        error
            .to_string()
            .contains("similar instances:\n  main  1.0  vanilla")
    );
}

#[tokio::test]
async fn edit_to_vanilla_clears_existing_loader_offline_and_keeps_worlds() {
    let (context, paths) = setup_with_instance("cli-instance-command-edit-vanilla").await;
    let world = paths
        .instance_game_dir(&stored(&paths, "main").id)
        .join("saves")
        .join("w.dat");
    std::fs::create_dir_all(world.parent().unwrap()).unwrap();
    std::fs::write(&world, "world-data").unwrap();
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    registry
        .update("main", |instance| {
            instance.loader = Some(kiri_meta::loader::Loader::fabric("0.16.9"));
        })
        .unwrap();

    execute(
        &context,
        edit("main", InstanceSetting::Loader(LoaderChoice::Vanilla)),
    )
    .await
    .unwrap();

    assert_eq!(stored(&paths, "main").loader, None);
    assert_eq!(std::fs::read_to_string(world).unwrap(), "world-data");
}

#[tokio::test]
async fn editing_without_a_setting_changes_nothing() {
    let (context, paths) = setup_with_instance("cli-instance-command-edit-show").await;
    let before = stored(&paths, "main");

    execute(
        &context,
        InstanceAction::Edit {
            instance: "main".to_owned(),
            setting: None,
        },
    )
    .await
    .unwrap();

    assert_eq!(stored(&paths, "main"), before);
}

#[test]
fn settings_show_defaults_for_what_is_unset() {
    let instance = kiri_core::instance::Instance::new("main", "1.20.1");

    assert_eq!(
        settings(&instance),
        "name             main\ndescription      none\nversion          1.20.1\nloader           vanilla\nmemory           default\njava             default\njvm-args         default\nresolution       auto\ndemo             off\nquick-play       default\nquick-play-path  default\nwrapper          default\nenv              default"
    );
}

#[test]
fn settings_show_what_is_set_with_arguments_quoted() {
    let instance = kiri_core::instance::Instance {
        id: kiri_core::instance::InstanceId::generate(),
        name: "main".to_owned(),
        description: Some("vanilla plus".to_owned()),
        version: "1.20.1".to_owned(),
        loader: Some(kiri_meta::loader::Loader::fabric("0.16.9")),
        max_memory_mib: Some(2048),
        java_path: Some("/opt/java".into()),
        jvm_args: vec!["-Dgreeting=hello world".to_owned(), "-Xss1m".to_owned()],
        resolution: Some(kiri_core::instance::Resolution {
            width: 1280,
            height: 720,
        }),
        side: Side::Client,
        demo: true,
        quick_play: Some(kiri_core::instance::QuickPlay::Singleplayer(
            "MyWorld".to_owned(),
        )),
        quick_play_path: Some("/tmp/qp.json".into()),
        wrapper_command: vec!["gamescope".to_owned(), "-f".to_owned(), "--".to_owned()],
        env: std::collections::BTreeMap::from([
            ("DRI_PRIME".to_owned(), "1".to_owned()),
            ("GREETING".to_owned(), "hello world".to_owned()),
        ]),
    };

    assert_eq!(
        settings(&instance),
        "name             main\ndescription      vanilla plus\nversion          1.20.1\nloader           fabric 0.16.9\nmemory           2048 MiB\njava             /opt/java\njvm-args         '-Dgreeting=hello world' -Xss1m\nresolution       1280x720\ndemo             on\nquick-play       singleplayer MyWorld\nquick-play-path  /tmp/qp.json\nwrapper          gamescope -f --\nenv              DRI_PRIME=1 GREETING='hello world'"
    );
}

#[test]
fn settings_styled_colors_keys_values_and_defaults() {
    let mocha = palettes::find("catppuccin-mocha").unwrap();
    let instance = kiri_core::instance::Instance {
        loader: Some(kiri_meta::loader::Loader::fabric("0.16.9")),
        ..kiri_core::instance::Instance::new("main", "1.20.1")
    };

    let styled = settings_styled(&instance, &mocha, true);

    assert_eq!(
        settings_styled(&instance, &mocha, false),
        settings(&instance)
    );
    assert!(
        styled.contains(&mocha.prompt.wrap("name             ")),
        "{styled:?}"
    );
    assert!(styled.contains(&mocha.accent.wrap("main")), "{styled:?}");
    assert!(
        styled.contains(&mocha.service.wrap("fabric 0.16.9")),
        "{styled:?}"
    );
    assert!(styled.contains(&mocha.muted.wrap("default")), "{styled:?}");
    assert!(styled.contains(&mocha.muted.wrap("auto")), "{styled:?}");
    assert!(styled.contains(&mocha.muted.wrap("off")), "{styled:?}");
}

#[tokio::test]
async fn edit_persists_resolution_demo_and_quick_play() {
    let (context, paths) = setup_with_instance("cli-instance-command-edit-launch-flags").await;

    for setting in [
        InstanceSetting::Resolution(Some(kiri_core::instance::Resolution {
            width: 1920,
            height: 1080,
        })),
        InstanceSetting::Demo(true),
        InstanceSetting::QuickPlay(Some(kiri_core::instance::QuickPlay::Multiplayer(
            "play.example.com:25565".to_owned(),
        ))),
        InstanceSetting::QuickPlayPath(Some("/tmp/quickplay.json".into())),
    ] {
        execute(&context, edit("main", setting)).await.unwrap();
    }

    let instance = stored(&paths, "main");
    assert_eq!(
        instance.resolution,
        Some(kiri_core::instance::Resolution {
            width: 1920,
            height: 1080,
        })
    );
    assert!(instance.demo);
    assert_eq!(
        instance.quick_play,
        Some(kiri_core::instance::QuickPlay::Multiplayer(
            "play.example.com:25565".to_owned()
        ))
    );
    assert_eq!(instance.quick_play_path, Some("/tmp/quickplay.json".into()));

    execute(&context, edit("main", InstanceSetting::Resolution(None)))
        .await
        .unwrap();
    assert_eq!(stored(&paths, "main").resolution, None);
}

#[tokio::test]
async fn duplicate_copies_settings_mods_and_saves_independently() {
    let (context, paths) = setup_with_instance("cli-instance-command-duplicate").await;
    execute(&context, edit("main", InstanceSetting::Memory(Some(3072))))
        .await
        .unwrap();
    let world = paths
        .instance_game_dir(&stored(&paths, "main").id)
        .join("saves")
        .join("w.dat");
    std::fs::create_dir_all(world.parent().unwrap()).unwrap();
    std::fs::write(&world, "world-data").unwrap();
    std::fs::write(
        paths.instance_mods_json(&stored(&paths, "main").id),
        r#"[{"id":"lithium"}]"#,
    )
    .unwrap();

    execute(
        &context,
        InstanceAction::Duplicate {
            source: "main".to_owned(),
            name: "copy".to_owned(),
        },
    )
    .await
    .unwrap();

    let copied = InstanceRegistry::load(&paths)
        .unwrap()
        .entries()
        .get("copy")
        .unwrap()
        .clone();
    assert_eq!(copied.version, "1.0");
    assert_eq!(copied.max_memory_mib, Some(3072));
    assert_eq!(
        std::fs::read_to_string(paths.instance_mods_json(&stored(&paths, "copy").id)).unwrap(),
        r#"[{"id":"lithium"}]"#
    );
    let copied_world = paths
        .instance_game_dir(&stored(&paths, "copy").id)
        .join("saves")
        .join("w.dat");
    assert_eq!(
        std::fs::read_to_string(&copied_world).unwrap(),
        "world-data"
    );
    std::fs::write(&copied_world, "changed").unwrap();
    assert_eq!(std::fs::read_to_string(&world).unwrap(), "world-data");
}

#[tokio::test]
async fn duplicate_of_an_unknown_source_suggests_similar_instances() {
    let (context, _) = setup_with_instance("cli-instance-command-duplicate-unknown").await;

    let error = execute(
        &context,
        InstanceAction::Duplicate {
            source: "mai".to_owned(),
            name: "copy".to_owned(),
        },
    )
    .await
    .unwrap_err();

    assert!(
        error
            .to_string()
            .contains("similar instances:\n  main  1.0  vanilla")
    );
}

#[tokio::test]
async fn duplicate_refuses_an_existing_target_name() {
    let (context, _) = setup_with_instance("cli-instance-command-duplicate-exists").await;

    let error = execute(
        &context,
        InstanceAction::Duplicate {
            source: "main".to_owned(),
            name: "main".to_owned(),
        },
    )
    .await
    .unwrap_err();

    assert!(error.to_string().contains("instance already exists: main"));
}

#[tokio::test]
async fn edit_renames_the_instance() {
    let (context, paths) = setup_with_instance("cli-instance-command-edit-name").await;

    execute(
        &context,
        edit("MAIN", InstanceSetting::Name("survival".to_owned())),
    )
    .await
    .unwrap();

    let registry = InstanceRegistry::load(&paths).unwrap();
    assert!(registry.entries().get("main").is_none());
    assert_eq!(registry.entries().get("survival").unwrap().version, "1.0");
}

#[tokio::test]
async fn edit_persists_merges_removes_and_clears_wrapper_and_env() {
    let (context, paths) = setup_with_instance("cli-instance-command-edit-wrapper-env").await;

    execute(
        &context,
        edit(
            "main",
            InstanceSetting::Wrapper(vec!["gamemoderun".to_owned(), "mangohud".to_owned()]),
        ),
    )
    .await
    .unwrap();
    execute(
        &context,
        edit(
            "main",
            InstanceSetting::Env(EnvEdit::Set(vec![
                ("DRI_PRIME".to_owned(), "1".to_owned()),
                ("FOO".to_owned(), "first".to_owned()),
            ])),
        ),
    )
    .await
    .unwrap();
    execute(
        &context,
        edit(
            "main",
            InstanceSetting::Env(EnvEdit::Set(vec![
                ("FOO".to_owned(), "second".to_owned()),
                ("BAR".to_owned(), "baz".to_owned()),
            ])),
        ),
    )
    .await
    .unwrap();

    let instance = stored(&paths, "main");
    assert_eq!(instance.wrapper_command, ["gamemoderun", "mangohud"]);
    assert_eq!(
        instance.env,
        std::collections::BTreeMap::from([
            ("BAR".to_owned(), "baz".to_owned()),
            ("DRI_PRIME".to_owned(), "1".to_owned()),
            ("FOO".to_owned(), "second".to_owned()),
        ])
    );

    execute(
        &context,
        edit(
            "main",
            InstanceSetting::Env(EnvEdit::Remove("BAR".to_owned())),
        ),
    )
    .await
    .unwrap();
    assert!(!stored(&paths, "main").env.contains_key("BAR"));
    assert_eq!(
        stored(&paths, "main")
            .env
            .get("DRI_PRIME")
            .map(String::as_str),
        Some("1")
    );

    execute(&context, edit("main", InstanceSetting::Wrapper(Vec::new())))
        .await
        .unwrap();
    execute(&context, edit("main", InstanceSetting::Env(EnvEdit::Clear)))
        .await
        .unwrap();
    assert!(stored(&paths, "main").wrapper_command.is_empty());
    assert!(stored(&paths, "main").env.is_empty());
}

#[tokio::test]
async fn export_and_import_restore_instance_with_explicit_and_default_names() {
    let (context, paths) = setup_with_instance("cli-instance-command-export-import").await;
    execute(&context, edit("main", InstanceSetting::Memory(Some(4096))))
        .await
        .unwrap();
    let save = paths
        .instance_game_dir(&stored(&paths, "main").id)
        .join("saves/world/level.dat");
    std::fs::create_dir_all(save.parent().unwrap()).unwrap();
    std::fs::write(&save, "saved-world").unwrap();

    let archive = paths.root().join("my backup.zip");
    execute(
        &context,
        InstanceAction::Export {
            instance: "main".to_owned(),
            output: Some(archive.clone()),
        },
    )
    .await
    .unwrap();
    assert!(archive.is_file());

    execute(
        &context,
        InstanceAction::Import {
            file: archive.clone(),
            name: Some("restored".to_owned()),
        },
    )
    .await
    .unwrap();
    execute(
        &context,
        InstanceAction::Import {
            file: archive.clone(),
            name: None,
        },
    )
    .await
    .unwrap();

    let registry = InstanceRegistry::load(&paths).unwrap();
    assert_eq!(
        registry.entries().get("restored").unwrap().max_memory_mib,
        Some(4096)
    );
    assert_eq!(
        std::fs::read_to_string(
            paths
                .instance_game_dir(&stored(&paths, "restored").id)
                .join("saves/world/level.dat")
        )
        .unwrap(),
        "saved-world"
    );
    assert_eq!(
        registry.entries().get("my backup").unwrap().max_memory_mib,
        Some(4096)
    );

    let missing_error = execute(
        &context,
        InstanceAction::Export {
            instance: "ghost".to_owned(),
            output: Some(paths.root().join("ghost.zip")),
        },
    )
    .await
    .unwrap_err();
    assert!(
        missing_error
            .to_string()
            .contains("instance not found: ghost")
    );

    let exists_error = execute(
        &context,
        InstanceAction::Import {
            file: archive,
            name: Some("main".to_owned()),
        },
    )
    .await
    .unwrap_err();
    assert!(
        exists_error
            .to_string()
            .contains("instance already exists: main")
    );
}
