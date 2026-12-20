use std::fs;

use kiri_core::{Error, instance::Instance, paths::Paths, registry::instance::InstanceRegistry};
use kiri_registry::{PersistedRegistry, nameable::Nameable};

fn paths(test: &str) -> Paths {
    Paths::new(crate::common::fresh_dir(test))
}

fn steve(name: &str) -> Instance {
    Instance {
        name: name.to_owned(),
        version: "1.20.1".to_owned(),
        ..Instance::default()
    }
}

fn registry_with(paths: &Paths, names: &[&str]) -> InstanceRegistry {
    let mut registry = InstanceRegistry::load(paths).unwrap();
    names
        .iter()
        .for_each(|name| registry.add(steve(name)).unwrap());
    registry
}

fn names(registry: &InstanceRegistry) -> Vec<&str> {
    registry.entries().iter().map(Nameable::name).collect()
}

#[test]
fn add_makes_the_game_directory_and_the_json() {
    let paths = paths("instance-add-layout");
    registry_with(&paths, &["main"]);

    assert!(paths.instance_game_dir("main").is_dir());
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.instance_json("main")).unwrap()).unwrap();
    assert_eq!(json, serde_json::json!({"version": "1.20.1"}));
}

#[test]
fn add_leaves_no_temporary_file_behind() {
    let paths = paths("instance-add-no-tmp");
    registry_with(&paths, &["main"]);

    let mut files: Vec<_> = fs::read_dir(paths.instance_dir("main"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    assert_eq!(files, [".minecraft", "instance.json"]);
}

#[test]
fn add_refuses_an_existing_name_and_keeps_it_intact() {
    let paths = paths("instance-add-twice");
    let mut registry = registry_with(&paths, &["main"]);
    let other = Instance {
        version: "1.7.10".to_owned(),
        ..steve("main")
    };

    let error = registry.add(other).unwrap_err();

    assert!(matches!(error, Error::AlreadyExists { what: "instance", name } if name == "main"));
    assert_eq!(registry.entries().get("main").unwrap().version, "1.20.1");
    assert_eq!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("main")
            .unwrap()
            .version,
        "1.20.1"
    );
}

#[test]
fn add_refuses_a_name_taken_by_a_file() {
    let paths = paths("instance-add-file-in-the-way");
    fs::create_dir_all(paths.instances()).unwrap();
    fs::write(paths.instance_dir("main"), "").unwrap();
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    let error = registry.add(steve("main")).unwrap_err();

    assert!(matches!(error, Error::AlreadyExists { .. }));
    assert!(paths.instance_dir("main").is_file());
}

#[test]
fn names_that_escape_or_hide_are_rejected() {
    let paths = paths("instance-invalid-names");
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    ["", ".", "..", "../x", "a/b", ".hidden", "a b", "a\\b", "ü"]
        .iter()
        .for_each(|name| {
            assert!(
                matches!(
                    registry.add(steve(name)),
                    Err(Error::InvalidInstanceName { .. })
                ),
                "add accepted {name:?}"
            );
        });
}

#[test]
fn names_with_letters_digits_dash_underscore_and_dot_are_accepted() {
    let paths = paths("instance-valid-names");

    let registry = registry_with(&paths, &["main", "1.20.1", "Skyblock_2-final", "a.b"]);

    assert_eq!(
        names(&registry),
        ["1.20.1", "a.b", "main", "Skyblock_2-final"]
    );
}

#[test]
fn load_reads_back_what_add_wrote() {
    let paths = paths("instance-load");
    registry_with(&paths, &["main"]);

    let loaded = InstanceRegistry::load(&paths).unwrap();

    assert_eq!(loaded.entries().get("main"), Some(&steve("main")));
}

#[test]
fn lookup_ignores_case() {
    let paths = paths("instance-lookup-case");
    let registry = registry_with(&paths, &["Main"]);

    assert_eq!(registry.entries().get("mAIN").unwrap().name, "Main");
}

#[test]
fn load_fails_on_a_corrupt_instance() {
    let paths = paths("instance-load-corrupt");
    registry_with(&paths, &["main"]);
    fs::write(paths.instance_json("main"), "{ nope").unwrap();

    assert!(matches!(
        InstanceRegistry::load(&paths),
        Err(Error::Json(_))
    ));
}

#[test]
fn load_is_empty_without_an_instances_directory() {
    let registry = InstanceRegistry::load(&paths("instance-load-none")).unwrap();

    assert!(names(&registry).is_empty());
}

#[test]
fn entries_are_sorted_alphabetically_ignoring_case() {
    let paths = paths("instance-sorted");
    let registry = registry_with(&paths, &["zeta", "Alpha", "beta"]);

    assert_eq!(names(&registry), ["Alpha", "beta", "zeta"]);
    assert_eq!(
        names(&InstanceRegistry::load(&paths).unwrap()),
        ["Alpha", "beta", "zeta"]
    );
}

#[test]
fn load_skips_entries_that_are_not_instances() {
    let paths = paths("instance-load-strays");
    registry_with(&paths, &["main"]);
    fs::create_dir_all(paths.instance_dir("empty-dir")).unwrap();
    fs::write(paths.instances().join("notes.txt"), "").unwrap();
    fs::create_dir_all(paths.instance_dir(".trash")).unwrap();
    fs::create_dir_all(paths.instances().join(".tmp.partial.dir.1.0")).unwrap();
    fs::create_dir_all(paths.instances().join(".removing.old.dir.1.0")).unwrap();

    let registry = InstanceRegistry::load(&paths).unwrap();

    assert_eq!(names(&registry), ["main"]);
}

#[test]
fn remove_deletes_the_whole_instance_directory_and_returns_it() {
    let paths = paths("instance-remove");
    let mut registry = registry_with(&paths, &["main", "other"]);
    fs::write(paths.instance_game_dir("main").join("options.txt"), "x").unwrap();

    let removed = registry.remove("main").unwrap();

    assert_eq!(removed.name, "main");
    assert!(!paths.instance_dir("main").exists());
    assert!(paths.instance_dir("other").exists());
    assert_eq!(names(&registry), ["other"]);
}

#[test]
fn remove_reports_a_missing_instance() {
    let paths = paths("instance-remove-missing");
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    let error = registry.remove("ghost").unwrap_err();

    assert_eq!(error.to_string(), "instance not found: ghost");
}

#[test]
fn a_removed_name_can_be_added_again() {
    let paths = paths("instance-readd");
    let mut registry = registry_with(&paths, &["main"]);
    registry.remove("main").unwrap();

    registry.add(steve("main")).unwrap();

    assert_eq!(names(&registry), ["main"]);
}

#[test]
fn clear_removes_every_instance_and_counts_them() {
    let paths = paths("instance-clear");
    let mut registry = registry_with(&paths, &["a", "b", "c"]);

    assert_eq!(registry.clear().unwrap(), 3);

    assert!(names(&registry).is_empty());
    assert!(!paths.instance_dir("a").exists());
    assert!(names(&InstanceRegistry::load(&paths).unwrap()).is_empty());
}

#[test]
fn clear_of_an_empty_registry_removes_nothing() {
    let mut registry = InstanceRegistry::load(&paths("instance-clear-empty")).unwrap();

    assert_eq!(registry.clear().unwrap(), 0);
}

#[test]
fn optional_settings_are_stored_in_camel_case_and_read_back() {
    let paths = paths("instance-optional-settings");
    let configured = Instance {
        jvm_args: vec!["-Dfoo=bar".to_owned()],
        max_memory_mib: Some(4096),
        java_path: Some("/opt/java/bin/java".into()),
        ..steve("main")
    };
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    registry.add(configured.clone()).unwrap();

    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.instance_json("main")).unwrap()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "version": "1.20.1",
            "jvmArgs": ["-Dfoo=bar"],
            "maxMemoryMib": 4096,
            "javaPath": "/opt/java/bin/java",
        })
    );
    assert_eq!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("main"),
        Some(&configured)
    );
}

#[test]
fn an_instance_json_of_an_older_release_still_loads() {
    let paths = paths("instance-older-json");
    fs::create_dir_all(paths.instance_dir("main")).unwrap();
    fs::write(
        paths.instance_json("main"),
        r#"{"version": "1.20.1", "username": "Steve", "account": "Steve"}"#,
    )
    .unwrap();

    let registry = InstanceRegistry::load(&paths).unwrap();

    assert_eq!(registry.entries().get("main"), Some(&steve("main")));
}

#[test]
fn update_changes_the_instance_in_memory_and_on_disk() {
    let paths = paths("instance-update");
    let mut registry = registry_with(&paths, &["main", "other"]);

    registry
        .update("main", |instance| {
            instance.max_memory_mib = Some(2048);
            instance.java_path = Some("/opt/java/bin/java".into());
        })
        .unwrap();

    let expected = Instance {
        max_memory_mib: Some(2048),
        java_path: Some("/opt/java/bin/java".into()),
        ..steve("main")
    };
    assert_eq!(registry.entries().get("main"), Some(&expected));
    assert_eq!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("main"),
        Some(&expected)
    );
    assert_eq!(registry.entries().get("other"), Some(&steve("other")));
}

#[test]
fn update_can_remove_a_setting() {
    let paths = paths("instance-update-unset");
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    registry
        .add(Instance {
            max_memory_mib: Some(2048),
            ..steve("main")
        })
        .unwrap();

    registry
        .update("main", |instance| instance.max_memory_mib = None)
        .unwrap();

    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.instance_json("main")).unwrap()).unwrap();
    assert_eq!(json, serde_json::json!({"version": "1.20.1"}));
}

#[test]
fn update_finds_the_instance_ignoring_case_and_keeps_its_name() {
    let paths = paths("instance-update-case");
    let mut registry = registry_with(&paths, &["Main"]);

    registry
        .update("mAIN", |instance| {
            instance.name = "renamed".to_owned();
            instance.version = "1.7.10".to_owned();
        })
        .unwrap();

    assert_eq!(names(&registry), ["Main"]);
    assert_eq!(registry.entries().get("main").unwrap().version, "1.7.10");
    assert!(paths.instance_json("Main").is_file());
    assert!(!paths.instance_dir("renamed").exists());
}

#[test]
fn update_of_an_unknown_instance_is_not_found_and_never_runs_the_change() {
    let paths = paths("instance-update-missing");
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let mut ran = false;

    let error = registry.update("ghost", |_| ran = true).unwrap_err();

    assert_eq!(error.to_string(), "instance not found: ghost");
    assert!(!ran);
}

#[test]
fn a_failed_write_leaves_the_instance_as_it_was() {
    let paths = paths("instance-update-unwritable");
    let mut registry = registry_with(&paths, &["main"]);
    fs::remove_dir_all(paths.instance_dir("main")).unwrap();

    let error = registry
        .update("main", |instance| instance.max_memory_mib = Some(1))
        .unwrap_err();

    assert!(matches!(error, Error::NotFound { .. }));
    assert_eq!(registry.entries().get("main"), Some(&steve("main")));
}

#[test]
fn update_reloads_changes_made_by_another_registry() {
    let paths = paths("instance-update-reload");
    let mut first = registry_with(&paths, &["main"]);
    let mut second = InstanceRegistry::load(&paths).unwrap();

    first
        .update("main", |instance| instance.max_memory_mib = Some(4096))
        .unwrap();
    second
        .update("main", |instance| {
            instance.java_path = Some("/opt/java/bin/java".into());
        })
        .unwrap();

    let reloaded = InstanceRegistry::load(&paths).unwrap();
    let updated = reloaded.entries().get("main").unwrap();
    assert_eq!(updated.max_memory_mib, Some(4096));
    assert_eq!(updated.java_path, Some("/opt/java/bin/java".into()));
}

#[test]
fn loader_round_trips_and_omits_when_vanilla() {
    let paths = paths("instance-loader-roundtrip");
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let fabric = Instance {
        loader: Some(kiri_meta::loader::Loader::fabric("0.16.9")),
        ..steve("modded")
    };
    registry.add(fabric.clone()).unwrap();

    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.instance_json("modded")).unwrap()).unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "version": "1.20.1",
            "loader": {
                "kind": "fabric",
                "version": "0.16.9"
            }
        })
    );
    assert_eq!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("modded"),
        Some(&fabric)
    );
}

#[test]
fn duplicate_copies_settings_mods_and_game_files_independently() {
    let paths = paths("instance-duplicate-full");
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let source = Instance {
        name: "main".to_owned(),
        version: "1.20.1".to_owned(),
        loader: Some(kiri_meta::loader::Loader::fabric("0.16.9")),
        jvm_args: vec!["-XX:+UseZGC".to_owned()],
        max_memory_mib: Some(4096),
        java_path: Some("/opt/java/bin/java".into()),
        resolution: Some(kiri_core::instance::Resolution {
            width: 1280,
            height: 720,
        }),
        demo: true,
        quick_play: Some(kiri_core::instance::QuickPlay::Singleplayer(
            "World".to_owned(),
        )),
        quick_play_path: Some("/tmp/qp.json".into()),
        wrapper_command: vec!["gamemoderun".to_owned()],
        env: std::collections::BTreeMap::from([("DRI_PRIME".to_owned(), "1".to_owned())]),
    };
    registry.add(source.clone()).unwrap();
    let save = paths
        .instance_game_dir("main")
        .join("saves/world/level.dat");
    fs::create_dir_all(save.parent().unwrap()).unwrap();
    fs::write(&save, "original-world").unwrap();
    fs::write(paths.instance_mods_json("main"), r#"[{"id":"sodium"}]"#).unwrap();
    fs::write(paths.instance_dir("main").join(".lock"), "").unwrap();

    let copied = registry.duplicate("main", "copy").unwrap();

    let expected = Instance {
        name: "copy".to_owned(),
        ..source
    };
    assert_eq!(copied, expected);
    assert_eq!(registry.entries().get("copy"), Some(&expected));
    assert_eq!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("copy"),
        Some(&expected)
    );
    assert_eq!(
        fs::read_to_string(paths.instance_mods_json("copy")).unwrap(),
        r#"[{"id":"sodium"}]"#
    );
    let copied_save = paths
        .instance_game_dir("copy")
        .join("saves/world/level.dat");
    assert_eq!(fs::read_to_string(&copied_save).unwrap(), "original-world");
    assert!(!paths.instance_dir("copy").join(".lock").exists());

    fs::write(&copied_save, "edited-world").unwrap();
    assert_eq!(fs::read_to_string(&save).unwrap(), "original-world");
}

#[test]
fn duplicate_finds_source_ignoring_case_and_reloads_disk_changes() {
    let paths = paths("instance-duplicate-reload");
    let mut first = registry_with(&paths, &["Main"]);
    let mut second = InstanceRegistry::load(&paths).unwrap();

    first
        .update("main", |instance| instance.max_memory_mib = Some(6144))
        .unwrap();
    let copied = second.duplicate("mAIN", "clone").unwrap();

    assert_eq!(copied.name, "clone");
    assert_eq!(copied.max_memory_mib, Some(6144));
    assert_eq!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("clone")
            .unwrap()
            .max_memory_mib,
        Some(6144)
    );
}

#[test]
fn duplicate_rejects_missing_source_invalid_name_and_existing_target() {
    let paths = paths("instance-duplicate-errors");
    let mut registry = registry_with(&paths, &["Main"]);
    fs::write(paths.instance_dir("taken"), "").unwrap();

    assert!(matches!(
        registry.duplicate("ghost", "copy"),
        Err(Error::NotFound {
            what: "instance",
            ..
        })
    ));
    assert!(matches!(
        registry.duplicate("Main", "../bad"),
        Err(Error::InvalidInstanceName { .. })
    ));
    assert!(matches!(
        registry.duplicate("Main", "main"),
        Err(Error::AlreadyExists {
            what: "instance",
            ..
        })
    ));
    assert!(matches!(
        registry.duplicate("Main", "taken"),
        Err(Error::AlreadyExists {
            what: "instance",
            ..
        })
    ));

    let stray_tmp = fs::read_dir(paths.instances())
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().starts_with(".tmp."));
    assert!(!stray_tmp);
}
