use std::fs;

use kiri_core::{
    Error,
    backup::{adopt_world_backups, list_removed_instances, list_world_backups},
    dedicated_server::eula,
    game_lock::hold_while_running,
    instance::{Instance, InstanceId},
    paths::Paths,
    registry::instance::InstanceRegistry,
};
use kiri_meta::side::Side;
use kiri_registry::{PersistedRegistry, nameable::Nameable};

use crate::common::{id, stored};

fn paths(test: &str) -> Paths {
    Paths::new(crate::common::fresh_dir(test))
}

fn steve(name: &str) -> Instance {
    Instance::new(name, "1.20.1")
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

    assert!(paths.instance_game_dir(&stored(&paths, "main").id).is_dir());
    let json: serde_json::Value =
        serde_json::from_slice(&fs::read(paths.instance_json(&stored(&paths, "main").id)).unwrap())
            .unwrap();
    assert_eq!(
        json,
        serde_json::json!({"name": "main", "version": "1.20.1"})
    );
}

#[test]
fn add_leaves_no_temporary_file_behind() {
    let paths = paths("instance-add-no-tmp");
    registry_with(&paths, &["main"]);

    let mut files: Vec<_> = fs::read_dir(paths.instance_dir(&stored(&paths, "main").id))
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
fn registries_loaded_before_each_other_cannot_add_the_same_name() {
    let paths = paths("instance-add-race");
    let mut first = InstanceRegistry::load(&paths).unwrap();
    let mut second = InstanceRegistry::load(&paths).unwrap();
    first.add(steve("main")).unwrap();

    let error = second.add(steve("MAIN")).unwrap_err();

    assert!(matches!(error, Error::AlreadyExists { .. }));
    assert_eq!(names(&InstanceRegistry::load(&paths).unwrap()), ["main"]);
}

#[test]
fn blank_padded_and_control_character_names_are_rejected() {
    let paths = paths("instance-invalid-names");
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    ["", " ", " main", "main ", "a\nb", "a\0b"]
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
fn any_readable_name_is_accepted_and_never_becomes_a_path() {
    let paths = paths("instance-valid-names");
    let chosen = [
        "../escape",
        ".hidden",
        "CON",
        "Mein Überleben 🌲",
        "a/b",
        "日本語",
    ];

    registry_with(&paths, &chosen);

    let loaded = InstanceRegistry::load(&paths).unwrap();
    assert_eq!(names(&loaded).len(), chosen.len());
    chosen.iter().for_each(|name| {
        let instance = loaded.entries().get(name).unwrap();
        assert_eq!(&instance.name, name);
        assert_eq!(
            paths.instance_dir(&instance.id).parent().unwrap(),
            paths.instances()
        );
        assert!(paths.instance_json(&instance.id).is_file());
    });
    assert!(!paths.root().join("escape").exists());
}

#[test]
fn load_reads_back_what_add_wrote() {
    let paths = paths("instance-load");
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    let instance = Instance {
        description: Some("for the weekend".to_owned()),
        ..steve("main")
    };
    registry.add(instance.clone()).unwrap();

    let loaded = InstanceRegistry::load(&paths).unwrap();

    assert_eq!(loaded.entries().get("main"), Some(&instance));
}

#[test]
fn lookup_ignores_case() {
    let paths = paths("instance-lookup-case");
    let registry = registry_with(&paths, &["Main"]);

    assert_eq!(registry.entries().get("mAIN").unwrap().name, "Main");
}

#[test]
fn load_reports_a_corrupt_instance_and_keeps_the_others() {
    let paths = paths("instance-load-corrupt");
    registry_with(&paths, &["main", "other"]);
    let broken = stored(&paths, "main").id;
    fs::write(paths.instance_json(&broken), "{ nope").unwrap();

    let registry = InstanceRegistry::load(&paths).unwrap();

    assert_eq!(names(&registry), ["other"]);
    let [unreadable] = registry.unreadable() else {
        panic!("{:?}", registry.unreadable());
    };
    assert_eq!(unreadable.id, broken);
    assert!(matches!(unreadable.error, Error::Json(_)));
}

#[test]
fn load_reports_the_second_of_two_instances_with_one_name() {
    let paths = paths("instance-load-same-name");
    ["aaa", "bbb"].iter().for_each(|directory| {
        fs::create_dir_all(paths.instance_dir(&id(directory))).unwrap();
        fs::write(
            paths.instance_json(&id(directory)),
            r#"{"name": "main", "version": "1.20.1"}"#,
        )
        .unwrap();
    });

    let registry = InstanceRegistry::load(&paths).unwrap();

    assert_eq!(registry.entries().get("main").unwrap().id, id("aaa"));
    assert_eq!(registry.unreadable()[0].id, id("bbb"));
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
    fs::create_dir_all(paths.instances().join("empty-dir")).unwrap();
    fs::write(paths.instances().join("notes.txt"), "").unwrap();
    fs::create_dir_all(paths.instances().join(".trash")).unwrap();
    fs::create_dir_all(paths.instances().join(".tmp.partial.dir.1.0")).unwrap();
    fs::create_dir_all(paths.instances().join(".removing.old.dir.1.0")).unwrap();

    let registry = InstanceRegistry::load(&paths).unwrap();

    assert_eq!(names(&registry), ["main"]);
}

#[test]
fn remove_deletes_the_whole_instance_directory_and_returns_it() {
    let paths = paths("instance-remove");
    let mut registry = registry_with(&paths, &["main", "other"]);
    let (main, other) = (stored(&paths, "main"), stored(&paths, "other"));
    fs::write(paths.instance_game_dir(&main.id).join("options.txt"), "x").unwrap();

    let removed = registry.remove("main").unwrap();

    assert_eq!(removed, main);
    assert!(!paths.instance_dir(&main.id).exists());
    assert!(paths.instance_dir(&other.id).exists());
    assert_eq!(names(&registry), ["other"]);
}

fn write_world_backup(paths: &Paths, id: &InstanceId, name: &str) {
    let directory = paths.world_backups_dir(id, "world").unwrap();
    fs::create_dir_all(&directory).unwrap();
    fs::write(directory.join(format!("{name}.zip")), id.as_str()).unwrap();
}

#[test]
fn world_backups_of_a_removed_instance_are_not_inherited_but_can_be_adopted() {
    let paths = paths("instance-remove-backups");
    let mut registry = registry_with(&paths, &["main"]);
    let old = stored(&paths, "main").id;
    write_world_backup(&paths, &old, "snap");
    registry.remove("main").unwrap();
    registry.add(steve("main")).unwrap();
    let new = stored(&paths, "main");
    write_world_backup(&paths, &new.id, "snap");
    assert_eq!(list_world_backups(&paths, &new.id, None).unwrap().len(), 1);

    let removed = list_removed_instances(&paths).unwrap();
    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].name, "main");
    assert_eq!(adopt_world_backups(&paths, &removed[0], &new).unwrap(), 1);

    let backups: Vec<_> = list_world_backups(&paths, &new.id, None)
        .unwrap()
        .into_iter()
        .map(|entry| (entry.name, fs::read_to_string(entry.path).unwrap()))
        .collect();
    assert_eq!(
        backups,
        [
            ("snap-1".to_owned(), old.to_string()),
            ("snap".to_owned(), new.id.to_string())
        ]
    );
    assert!(list_removed_instances(&paths).unwrap().is_empty());
    assert!(!paths.instance_world_backups_dir(&old).exists());
}

#[test]
fn backups_from_before_ids_are_listed_under_their_directory_name() {
    let paths = paths("instance-removed-old-backups");
    write_world_backup(&paths, &id("survival"), "snap");

    let removed = list_removed_instances(&paths).unwrap();

    assert_eq!(removed.len(), 1);
    assert_eq!(removed[0].name, "survival");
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

    let first = stored(&paths, "a").id;

    assert_eq!(registry.clear().unwrap(), 3);

    assert!(names(&registry).is_empty());
    assert!(!paths.instance_dir(&first).exists());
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
        serde_json::from_slice(&fs::read(paths.instance_json(&stored(&paths, "main").id)).unwrap())
            .unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "name": "main",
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
fn an_instance_of_an_older_release_is_named_after_its_directory() {
    let paths = paths("instance-older-json");
    fs::create_dir_all(paths.instance_dir(&id("main"))).unwrap();
    fs::write(
        paths.instance_json(&id("main")),
        r#"{"version": "1.20.1", "username": "Steve", "account": "Steve"}"#,
    )
    .unwrap();

    let mut registry = InstanceRegistry::load(&paths).unwrap();
    assert_eq!(
        registry.entries().get("main"),
        Some(&Instance {
            id: id("main"),
            ..steve("main")
        })
    );

    registry.rename("main", "Survival").unwrap();
    assert_eq!(stored(&paths, "Survival").id, id("main"));
}

#[test]
fn update_changes_the_instance_in_memory_and_on_disk() {
    let paths = paths("instance-update");
    let mut registry = registry_with(&paths, &["main", "other"]);
    let (main, other) = (stored(&paths, "main"), stored(&paths, "other"));

    registry
        .update("main", |instance| {
            instance.max_memory_mib = Some(2048);
            instance.java_path = Some("/opt/java/bin/java".into());
        })
        .unwrap();

    let expected = Instance {
        max_memory_mib: Some(2048),
        java_path: Some("/opt/java/bin/java".into()),
        ..main
    };
    assert_eq!(registry.entries().get("main"), Some(&expected));
    assert_eq!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("main"),
        Some(&expected)
    );
    assert_eq!(registry.entries().get("other"), Some(&other));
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
        serde_json::from_slice(&fs::read(paths.instance_json(&stored(&paths, "main").id)).unwrap())
            .unwrap();
    assert_eq!(
        json,
        serde_json::json!({"name": "main", "version": "1.20.1"})
    );
}

#[test]
fn update_finds_the_instance_ignoring_case_and_keeps_its_name_and_id() {
    let paths = paths("instance-update-case");
    let mut registry = registry_with(&paths, &["Main"]);
    let before = stored(&paths, "Main").id;

    registry
        .update("mAIN", |instance| {
            instance.id = id("other");
            instance.name = "renamed".to_owned();
            instance.version = "1.7.10".to_owned();
        })
        .unwrap();

    assert_eq!(names(&registry), ["Main"]);
    let updated = stored(&paths, "Main");
    assert_eq!(updated.version, "1.7.10");
    assert_eq!(updated.id, before);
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
    let main = stored(&paths, "main");
    fs::remove_dir_all(paths.instance_dir(&main.id)).unwrap();

    let error = registry
        .update("main", |instance| instance.max_memory_mib = Some(1))
        .unwrap_err();

    assert!(matches!(error, Error::NotFound { .. }));
    assert_eq!(registry.entries().get("main"), Some(&main));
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
fn rename_changes_only_the_name() {
    let paths = paths("instance-rename");
    let mut registry = registry_with(&paths, &["Main", "other"]);
    let before = stored(&paths, "Main");
    let options = paths.instance_game_dir(&before.id).join("options.txt");
    fs::write(&options, "fov:1").unwrap();
    write_world_backup(&paths, &before.id, "snap");

    registry.rename("mAIN", "Zeta / Ω").unwrap();

    assert_eq!(names(&registry), ["other", "Zeta / Ω"]);
    let renamed = stored(&paths, "zeta / ω");
    assert_eq!(
        renamed,
        Instance {
            name: "Zeta / Ω".to_owned(),
            ..before
        }
    );
    assert!(options.is_file());
    assert_eq!(
        list_world_backups(&paths, &renamed.id, None).unwrap().len(),
        1
    );
}

#[test]
fn rename_can_change_only_the_case_or_nothing() {
    let paths = paths("instance-rename-case");
    let mut registry = registry_with(&paths, &["main"]);

    registry.rename("main", "Main").unwrap();
    registry.rename("Main", "Main").unwrap();

    assert_eq!(names(&registry), ["Main"]);
    assert_eq!(names(&InstanceRegistry::load(&paths).unwrap()), ["Main"]);
}

#[test]
fn rename_rejects_missing_source_invalid_name_and_existing_target() {
    let paths = paths("instance-rename-errors");
    let mut registry = registry_with(&paths, &["main", "other"]);
    registry_with(&paths, &["added-later"]);

    assert!(matches!(
        registry.rename("ghost", "new"),
        Err(Error::NotFound {
            what: "instance",
            ..
        })
    ));
    assert!(matches!(
        registry.rename("main", " padded"),
        Err(Error::InvalidInstanceName { .. })
    ));
    ["OTHER", "added-later"].iter().for_each(|name| {
        assert!(matches!(
            registry.rename("main", name),
            Err(Error::AlreadyExists {
                what: "instance",
                ..
            })
        ));
    });
    assert_eq!(names(&registry), ["added-later", "main", "other"]);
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

    let json: serde_json::Value = serde_json::from_slice(
        &fs::read(paths.instance_json(&stored(&paths, "modded").id)).unwrap(),
    )
    .unwrap();
    assert_eq!(
        json,
        serde_json::json!({
            "name": "modded",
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
        id: InstanceId::generate(),
        name: "main".to_owned(),
        description: Some("the original".to_owned()),
        version: "1.20.1".to_owned(),
        loader: Some(kiri_meta::loader::Loader::fabric("0.16.9")),
        jvm_args: vec!["-XX:+UseZGC".to_owned()],
        max_memory_mib: Some(4096),
        java_path: Some("/opt/java/bin/java".into()),
        resolution: Some(kiri_core::instance::Resolution {
            width: 1280,
            height: 720,
        }),
        side: Side::Client,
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
        .instance_game_dir(&stored(&paths, "main").id)
        .join("saves/world/level.dat");
    fs::create_dir_all(save.parent().unwrap()).unwrap();
    fs::write(&save, "original-world").unwrap();
    fs::write(
        paths.instance_mods_json(&stored(&paths, "main").id),
        r#"[{"id":"sodium"}]"#,
    )
    .unwrap();
    fs::write(
        paths.instance_dir(&stored(&paths, "main").id).join(".lock"),
        "",
    )
    .unwrap();

    let copied = registry.duplicate("main", "copy").unwrap();

    assert_ne!(copied.id, source.id);
    let expected = Instance {
        id: copied.id.clone(),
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
        fs::read_to_string(paths.instance_mods_json(&stored(&paths, "copy").id)).unwrap(),
        r#"[{"id":"sodium"}]"#
    );
    let copied_save = paths
        .instance_game_dir(&stored(&paths, "copy").id)
        .join("saves/world/level.dat");
    assert_eq!(fs::read_to_string(&copied_save).unwrap(), "original-world");
    assert!(
        !paths
            .instance_dir(&stored(&paths, "copy").id)
            .join(".lock")
            .exists()
    );

    fs::write(&copied_save, "edited-world").unwrap();
    assert_eq!(fs::read_to_string(&save).unwrap(), "original-world");
}

#[cfg(unix)]
#[test]
fn duplicate_links_mod_and_pack_files_but_copies_what_the_game_edits() {
    use std::os::unix::fs::MetadataExt;

    let paths = paths("instance-duplicate-links");
    let mut registry = registry_with(&paths, &["main"]);
    let game_dir = paths.instance_game_dir(&stored(&paths, "main").id);
    let files = [
        ("mods/sodium.jar", true),
        ("mods/lithium.jar.disabled", true),
        ("resourcepacks/faithful.zip", true),
        ("mods/readme.txt", false),
        ("saves/world/level.dat", false),
        ("options.txt", false),
    ];
    files.iter().for_each(|(file, _)| {
        let file = game_dir.join(file);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, "content").unwrap();
    });

    registry.duplicate("main", "copy").unwrap();

    let copied_dir = paths.instance_game_dir(&stored(&paths, "copy").id);
    files.iter().for_each(|(file, is_linked)| {
        let original = fs::metadata(game_dir.join(file)).unwrap();
        let copied = fs::metadata(copied_dir.join(file)).unwrap();
        assert_eq!(original.ino() == copied.ino(), *is_linked, "{file}");
    });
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

    assert!(matches!(
        registry.duplicate("ghost", "copy"),
        Err(Error::NotFound {
            what: "instance",
            ..
        })
    ));
    assert!(matches!(
        registry.duplicate("Main", ""),
        Err(Error::InvalidInstanceName { .. })
    ));
    assert!(matches!(
        registry.duplicate("Main", "main"),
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

#[test]
fn export_and_import_round_trip_preserves_settings_mods_saves_and_empty_dirs() {
    use std::collections::BTreeMap;

    use kiri_core::instance::{QuickPlay, Resolution};
    use kiri_meta::loader::{Loader, LoaderKind};

    let paths = paths("instance-export-import-roundtrip");
    let mut registry = registry_with(&paths, &["Main"]);
    registry
        .update("Main", |instance| {
            instance.loader = Some(Loader {
                kind: LoaderKind::Fabric,
                version: "0.16.9".to_owned(),
            });
            instance.jvm_args = vec!["-XX:+UseG1GC".to_owned()];
            instance.max_memory_mib = Some(4096);
            instance.java_path = Some("/opt/java/bin/java".into());
            instance.resolution = Some(Resolution {
                width: 1280,
                height: 720,
            });
            instance.demo = true;
            instance.quick_play = Some(QuickPlay::Singleplayer("Survival".to_owned()));
            instance.quick_play_path = Some("qp.log".into());
            instance.wrapper_command = vec!["gamemoderun".to_owned()];
            instance.env = BTreeMap::from([("DRI_PRIME".to_owned(), "1".to_owned())]);
        })
        .unwrap();
    fs::write(
        paths.instance_mods_json(&stored(&paths, "Main").id),
        r#"[{"id":"sodium"}]"#,
    )
    .unwrap();
    let save = paths
        .instance_game_dir(&stored(&paths, "Main").id)
        .join("saves/world/level.dat");
    fs::create_dir_all(save.parent().unwrap()).unwrap();
    fs::write(&save, "world-data").unwrap();
    fs::create_dir_all(
        paths
            .instance_game_dir(&stored(&paths, "Main").id)
            .join("resourcepacks"),
    )
    .unwrap();
    fs::write(
        paths.instance_dir(&stored(&paths, "Main").id).join(".lock"),
        "busy",
    )
    .unwrap();

    let archive = paths.root().join("backups/main.zip");
    let exported_count = registry.export("mAIN", &archive).unwrap();
    assert_eq!(exported_count, 3);

    let mut target_registry = InstanceRegistry::load(&paths).unwrap();
    let imported = target_registry.import(&archive, "restored").unwrap();

    let expected = Instance {
        id: imported.id.clone(),
        name: "restored".to_owned(),
        ..registry.entries().get("Main").unwrap().clone()
    };
    assert_eq!(imported, expected);
    assert_eq!(target_registry.entries().get("restored"), Some(&expected));
    assert_eq!(
        InstanceRegistry::load(&paths)
            .unwrap()
            .entries()
            .get("restored"),
        Some(&expected)
    );
    assert_eq!(
        fs::read_to_string(paths.instance_mods_json(&stored(&paths, "restored").id)).unwrap(),
        r#"[{"id":"sodium"}]"#
    );
    assert_eq!(
        fs::read_to_string(
            paths
                .instance_game_dir(&stored(&paths, "restored").id)
                .join("saves/world/level.dat")
        )
        .unwrap(),
        "world-data"
    );
    assert!(
        paths
            .instance_game_dir(&stored(&paths, "restored").id)
            .join("resourcepacks")
            .is_dir()
    );
    assert!(
        !paths
            .instance_dir(&stored(&paths, "restored").id)
            .join(".lock")
            .exists()
    );
}

#[test]
fn export_reloads_latest_disk_state_and_rejects_missing_source() {
    let paths = paths("instance-export-reload-missing");
    let mut first = registry_with(&paths, &["Main"]);
    let second = InstanceRegistry::load(&paths).unwrap();
    first
        .update("Main", |instance| instance.max_memory_mib = Some(6144))
        .unwrap();

    let archive = paths.root().join("main.zip");
    second.export("Main", &archive).unwrap();
    let mut fresh = InstanceRegistry::load(&paths).unwrap();
    let imported = fresh.import(&archive, "reloaded").unwrap();
    assert_eq!(imported.max_memory_mib, Some(6144));

    let missing_archive = paths.root().join("missing.zip");
    assert!(matches!(
        second.export("ghost", &missing_archive),
        Err(Error::NotFound {
            what: "instance",
            ..
        })
    ));
    assert!(!missing_archive.exists());
}

#[test]
fn import_rejects_invalid_archives_and_conflicts_without_leaving_temp_dirs() {
    use std::io::Write;

    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

    let paths = paths("instance-import-errors");
    let mut registry = registry_with(&paths, &["Main"]);
    let write_zip = |name: &str, entries: &[(&str, &str)]| {
        let path = paths.root().join(name);
        let file = fs::File::create(&path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (entry_name, content) in entries {
            writer.start_file(*entry_name, options).unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }

        writer.finish().unwrap();
        path
    };

    assert!(matches!(
        registry.import(&paths.root().join("nope.zip"), "copy"),
        Err(Error::NotFound {
            what: "instance archive",
            ..
        })
    ));

    let corrupt = paths.root().join("corrupt.zip");
    fs::write(&corrupt, b"not a zip").unwrap();
    assert!(matches!(
        registry.import(&corrupt, "copy"),
        Err(Error::Zip { .. })
    ));

    let missing_json = write_zip("missing-json.zip", &[(".minecraft/options.txt", "fov:1")]);
    assert!(matches!(
        registry.import(&missing_json, "copy"),
        Err(Error::InvalidArchive { .. })
    ));

    let empty_version = write_zip(
        "empty-version.zip",
        &[("instance.json", r#"{"version":"  "}"#)],
    );
    assert!(matches!(
        registry.import(&empty_version, "copy"),
        Err(Error::InvalidArchive { .. })
    ));

    let traversal = write_zip(
        "traversal.zip",
        &[
            ("instance.json", r#"{"version":"1.20.1"}"#),
            ("../escape.txt", "boom"),
        ],
    );
    assert!(matches!(
        registry.import(&traversal, "copy"),
        Err(Error::UnsafePath(_))
    ));

    let absolute = write_zip(
        "absolute.zip",
        &[
            ("instance.json", r#"{"version":"1.20.1"}"#),
            ("/abs.txt", "boom"),
        ],
    );
    assert!(matches!(
        registry.import(&absolute, "copy"),
        Err(Error::UnsafePath(_))
    ));

    let valid = write_zip(
        "valid.zip",
        &[
            ("instance.json", r#"{"version":"1.20.1"}"#),
            (".lock", "ignore-me"),
        ],
    );
    assert!(matches!(
        registry.import(&valid, ""),
        Err(Error::InvalidInstanceName { .. })
    ));
    assert!(matches!(
        registry.import(&valid, "main"),
        Err(Error::AlreadyExists {
            what: "instance",
            ..
        })
    ));

    let minimal = registry.import(&valid, "minimal").unwrap();
    assert_eq!(minimal.version, "1.20.1");
    assert!(
        paths
            .instance_game_dir(&stored(&paths, "minimal").id)
            .is_dir()
    );
    assert!(
        !paths
            .instance_dir(&stored(&paths, "minimal").id)
            .join(".lock")
            .exists()
    );

    let stray_tmp = fs::read_dir(paths.instances())
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| entry.file_name().to_string_lossy().starts_with(".tmp."));
    assert!(!stray_tmp);
}

#[test]
fn new_instances_start_with_the_default_options() {
    let paths = Paths::new(crate::common::fresh_dir("registry_default_options"));
    fs::write(paths.default_options(), "fov:1.0\n").unwrap();
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    registry.add(Instance::new("main", "1.20.1")).unwrap();

    let options = paths.instance_options(&registry.entries().get("main").unwrap().id);
    assert_eq!(fs::read_to_string(options).unwrap(), "fov:1.0\n");
}

#[test]
fn a_game_dir_is_copied_without_the_files_of_its_launcher() {
    let paths = Paths::new(crate::common::fresh_dir("registry_game_dir"));
    let foreign = paths.root().join("foreign");
    fs::create_dir_all(foreign.join("mods")).unwrap();
    fs::create_dir_all(foreign.join("versions/1.20.1")).unwrap();
    fs::write(foreign.join("mods/a.jar"), "a").unwrap();
    fs::write(foreign.join("options.txt"), "fov:0.5").unwrap();
    fs::write(foreign.join("launcher_accounts.json"), "secret").unwrap();
    let mut registry = InstanceRegistry::load(&paths).unwrap();

    let instance = registry
        .add_with_game_dir(Instance::new("Copy", "1.20.1"), &foreign)
        .unwrap();
    let empty = registry
        .add_with_game_dir(
            Instance::new("Never started", "1.20.1"),
            &foreign.join("missing"),
        )
        .unwrap();

    let game_dir = paths.instance_game_dir(&instance.id);
    assert!(game_dir.join("mods/a.jar").is_file());
    assert!(game_dir.join("options.txt").is_file());
    assert!(!game_dir.join("versions").exists());
    assert!(!game_dir.join("launcher_accounts.json").exists());
    fs::write(game_dir.join("mods/a.jar"), "changed").unwrap();
    assert_eq!(fs::read_to_string(foreign.join("mods/a.jar")).unwrap(), "a");
    assert!(paths.instance_game_dir(&empty.id).is_dir());
}

#[test]
fn a_running_instance_is_neither_removed_nor_cleared() {
    let paths = paths("instance-remove-running");
    let mut registry = registry_with(&paths, &["idle", "played"]);
    let played = stored(&paths, "played");
    let running = hold_while_running(&paths, &played).unwrap();

    assert!(matches!(
        registry.remove("played"),
        Err(Error::InstanceRunning { .. })
    ));
    assert!(matches!(
        registry.clear(),
        Err(Error::InstanceRunning { .. })
    ));
    assert!(matches!(
        registry.duplicate("played", "copy"),
        Err(Error::InstanceRunning { .. })
    ));
    assert!(matches!(
        registry.export("played", &paths.root().join("played.zip")),
        Err(Error::InstanceRunning { .. })
    ));
    assert_eq!(names(&registry), ["idle", "played"]);
    assert!(paths.instance_dir(&played.id).is_dir());
    assert!(!paths.root().join("played.zip").exists());

    drop(running);
    assert_eq!(registry.clear().unwrap(), 2);
    assert!(!paths.instance_running_lock(&played.id).exists());
}

#[cfg(unix)]
#[test]
fn links_out_of_an_imported_game_dir_still_reach_their_target() {
    use std::os::unix::fs::symlink;

    let paths = paths("instance-import-links");
    let foreign = paths.root().join("launcher/pack/.minecraft");
    fs::create_dir_all(&foreign).unwrap();
    fs::create_dir_all(paths.root().join("launcher/shared")).unwrap();
    fs::write(paths.root().join("launcher/shared/a.txt"), "shared").unwrap();
    symlink("../../shared", foreign.join("saves")).unwrap();
    let mut registry = registry_with(&paths, &[]);

    let imported = registry
        .add_with_game_dir(Instance::new("Copy", "1.20.1"), &foreign)
        .unwrap();

    let linked = paths.instance_saves_dir(&imported.id).join("a.txt");
    assert_eq!(fs::read_to_string(linked).unwrap(), "shared");
}

fn registry_with_server(paths: &Paths) -> InstanceRegistry {
    let mut registry = InstanceRegistry::load(paths).unwrap();
    registry
        .add(Instance {
            side: Side::Server,
            ..steve("server")
        })
        .unwrap();
    registry
}

#[test]
fn a_new_server_is_only_reachable_from_this_computer() {
    let paths = paths("instance-server-properties");
    fs::create_dir_all(paths.root()).unwrap();
    fs::write(paths.default_options(), "fov:1.0\n").unwrap();

    registry_with_server(&paths);

    let server = stored(&paths, "server");
    assert!(server.side.is_server());
    assert_eq!(
        fs::read_to_string(paths.instance_server_properties(&server.id)).unwrap(),
        "server-ip=127.0.0.1\nonline-mode=false\nwhite-list=false\n"
    );
    assert!(!paths.instance_options(&server.id).exists());
}

#[test]
fn an_accepted_eula_is_neither_duplicated_nor_exported() {
    let paths = paths("instance-server-eula");
    let mut registry = registry_with_server(&paths);
    let server = stored(&paths, "server");
    eula::accept(&paths.instance_game_dir(&server.id)).unwrap();

    let copy = registry.duplicate("server", "copy").unwrap();
    let archive = paths.root().join("server.zip");
    registry.export("server", &archive).unwrap();
    let imported = registry.import(&archive, "imported").unwrap();

    for instance in [copy, imported] {
        assert!(instance.side.is_server());
        assert!(paths.instance_server_properties(&instance.id).is_file());
        assert!(!eula::is_accepted(&paths.instance_game_dir(&instance.id)).unwrap());
    }
}
