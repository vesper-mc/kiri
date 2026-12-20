mod common;

use std::fs;

use kiri_core::{
    Error,
    backup::{
        backup_config, backup_world, config_restore_conflicts, list_config_backups,
        list_world_backups, list_worlds, remove_config_backup, remove_world_backup, restore_config,
        restore_world, validate_backup_name, world_exists,
    },
    instance::Instance,
    paths::Paths,
    registry::instance::InstanceRegistry,
};
use kiri_registry::PersistedRegistry;

fn seed_instance(paths: &Paths, name: &str) {
    let mut registry = InstanceRegistry::load(paths).unwrap();
    registry
        .add(Instance {
            name: name.to_owned(),
            version: "1.20.1".to_owned(),
            ..Instance::default()
        })
        .unwrap();
}

#[test]
fn validate_backup_name_accepts_safe_names_and_rejects_invalid_ones() {
    assert!(validate_backup_name("before-update").is_ok());
    assert!(validate_backup_name("2026-12-20_20-30-00.bak").is_ok());
    assert!(matches!(
        validate_backup_name(""),
        Err(Error::InvalidBackupName { .. })
    ));
    assert!(matches!(
        validate_backup_name(".hidden"),
        Err(Error::InvalidBackupName { .. })
    ));
    assert!(matches!(
        validate_backup_name("../escape"),
        Err(Error::InvalidBackupName { .. })
    ));
    assert!(matches!(
        validate_backup_name("a/b"),
        Err(Error::InvalidBackupName { .. })
    ));
    assert!(matches!(
        validate_backup_name("has space"),
        Err(Error::InvalidBackupName { .. })
    ));
}

#[test]
fn list_worlds_returns_sorted_visible_directories() {
    let dir = common::fresh_dir("backup_list_worlds");
    let paths = Paths::new(&dir);
    seed_instance(&paths, "main");
    assert_eq!(list_worlds(&paths, "main").unwrap(), Vec::<String>::new());

    let saves = paths.instance_saves_dir("main");
    fs::create_dir_all(saves.join("Survival")).unwrap();
    fs::create_dir_all(saves.join("New World")).unwrap();
    fs::create_dir_all(saves.join(".tmp.staging")).unwrap();
    fs::write(saves.join("readme.txt"), "ignore").unwrap();

    assert_eq!(
        list_worlds(&paths, "main").unwrap(),
        vec!["New World".to_owned(), "Survival".to_owned()]
    );
    assert!(world_exists(&paths, "main", "New World").unwrap());
    assert!(!world_exists(&paths, "main", "Missing").unwrap());
}

#[test]
fn world_backup_and_restore_roundtrip_replaces_existing_and_recreates_deleted() {
    let dir = common::fresh_dir("backup_world_roundtrip");
    let paths = Paths::new(&dir);
    seed_instance(&paths, "main");
    let world_dir = paths.instance_saves_dir("main").join("New World");
    fs::create_dir_all(world_dir.join("region")).unwrap();
    fs::create_dir_all(world_dir.join("datapacks")).unwrap();
    fs::write(world_dir.join("level.dat"), "original-level").unwrap();
    fs::write(world_dir.join("region/r.0.0.mca"), "original-chunk").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(world_dir.join("level.dat"), world_dir.join("link.dat")).unwrap();

    let backup = backup_world(&paths, "main", "New World", Some("before-mods")).unwrap();
    assert_eq!(backup.name, "before-mods");
    assert_eq!(backup.files, 2);
    assert!(backup.size > 0);
    assert!(backup.path.exists());

    assert!(matches!(
        backup_world(&paths, "main", "New World", Some("before-mods")),
        Err(Error::AlreadyExists {
            what: "world backup",
            ..
        })
    ));

    fs::write(world_dir.join("level.dat"), "modified-level").unwrap();
    fs::write(world_dir.join("extra.txt"), "should-be-removed").unwrap();
    let restored = restore_world(&paths, "main", "New World", "before-mods").unwrap();
    assert_eq!(restored.files, 2);
    assert_eq!(
        fs::read_to_string(world_dir.join("level.dat")).unwrap(),
        "original-level"
    );
    assert_eq!(
        fs::read_to_string(world_dir.join("region/r.0.0.mca")).unwrap(),
        "original-chunk"
    );
    assert!(world_dir.join("datapacks").is_dir());
    assert!(!world_dir.join("extra.txt").exists());
    assert!(!world_dir.join("link.dat").exists());

    fs::remove_dir_all(&world_dir).unwrap();
    restore_world(&paths, "main", "New World", "before-mods").unwrap();
    assert_eq!(
        fs::read_to_string(world_dir.join("level.dat")).unwrap(),
        "original-level"
    );
}

#[test]
fn world_backup_default_names_disambiguate_and_list_remove_work() {
    let dir = common::fresh_dir("backup_world_list_remove");
    let paths = Paths::new(&dir);
    seed_instance(&paths, "main");
    let saves = paths.instance_saves_dir("main");
    fs::create_dir_all(saves.join("Alpha")).unwrap();
    fs::write(saves.join("Alpha/level.dat"), "a").unwrap();
    fs::create_dir_all(saves.join("Beta")).unwrap();
    fs::write(saves.join("Beta/level.dat"), "b").unwrap();

    let first = backup_world(&paths, "main", "Alpha", None).unwrap();
    let second = backup_world(&paths, "main", "Alpha", None).unwrap();
    assert_ne!(first.name, second.name);
    let beta = backup_world(&paths, "main", "Beta", Some("snap")).unwrap();

    let all = list_world_backups(&paths, "main", None).unwrap();
    assert_eq!(all.len(), 3);
    assert_eq!(all[0].world, "Alpha");
    assert_eq!(all[1].world, "Alpha");
    assert!(all[0].name > all[1].name);
    assert_eq!(all[2].world, "Beta");
    assert_eq!(all[2].name, beta.name);

    let alpha_only = list_world_backups(&paths, "main", Some("Alpha")).unwrap();
    assert_eq!(alpha_only.len(), 2);

    remove_world_backup(&paths, "main", "Beta", "snap").unwrap();
    assert!(!paths.world_backups_dir("main", "Beta").unwrap().exists());
    assert!(matches!(
        remove_world_backup(&paths, "main", "Beta", "snap"),
        Err(Error::NotFound {
            what: "world backup",
            ..
        })
    ));
}

#[test]
fn world_backup_missing_world_and_traversal_restore_fail_safely() {
    let dir = common::fresh_dir("backup_world_errors");
    let paths = Paths::new(&dir);
    seed_instance(&paths, "main");
    assert!(matches!(
        backup_world(&paths, "main", "Missing", None),
        Err(Error::NotFound { what: "world", .. })
    ));

    let world_dir = paths.instance_saves_dir("main").join("Safe");
    fs::create_dir_all(&world_dir).unwrap();
    fs::write(world_dir.join("level.dat"), "untouched").unwrap();

    let backup_dir = paths.world_backups_dir("main", "Safe").unwrap();
    fs::create_dir_all(&backup_dir).unwrap();
    let bad_zip = common::zip_bytes(&[("../escape.txt", "boom")]);
    fs::write(backup_dir.join("evil.zip"), bad_zip).unwrap();

    assert!(matches!(
        restore_world(&paths, "main", "Safe", "evil"),
        Err(Error::UnsafePath(_))
    ));
    assert_eq!(
        fs::read_to_string(world_dir.join("level.dat")).unwrap(),
        "untouched"
    );
    assert!(!paths.instance_saves_dir("main").join("escape.txt").exists());
}

#[test]
fn config_backup_captures_only_options_and_configs_and_restores_across_instances() {
    let dir = common::fresh_dir("backup_config_roundtrip");
    let paths = Paths::new(&dir);
    seed_instance(&paths, "source");
    seed_instance(&paths, "fresh");
    seed_instance(&paths, "existing");

    assert!(matches!(
        backup_config(&paths, "source", None),
        Err(Error::NotFound {
            what: "config files",
            ..
        })
    ));

    let source_game = paths.instance_game_dir("source");
    fs::write(source_game.join("options.txt"), "fov:1.0\n").unwrap();
    fs::write(source_game.join("optionsof.txt"), "ofFastRender:true\n").unwrap();
    fs::write(source_game.join("optionsshaders.txt"), "shaderPack=OFF\n").unwrap();
    fs::write(source_game.join("servers.dat"), "servers-bin").unwrap();
    fs::create_dir_all(source_game.join("config/sodium")).unwrap();
    fs::write(source_game.join("config/sodium/options.json"), "{}").unwrap();
    fs::create_dir_all(source_game.join("defaultconfigs/empty")).unwrap();
    fs::create_dir_all(source_game.join("mods")).unwrap();
    fs::write(source_game.join("mods/sodium.jar"), "not-config").unwrap();
    fs::create_dir_all(source_game.join("saves/MyWorld")).unwrap();
    fs::write(source_game.join("saves/MyWorld/level.dat"), "not-config").unwrap();

    let backup = backup_config(&paths, "source", Some("my-settings")).unwrap();
    assert_eq!(backup.name, "my-settings");
    assert_eq!(backup.files, 5);
    assert_eq!(list_config_backups(&paths).unwrap().len(), 1);

    assert!(
        config_restore_conflicts(&paths, "my-settings", "fresh")
            .unwrap()
            .is_empty()
    );
    let restored = restore_config(&paths, "my-settings", "fresh").unwrap();
    assert_eq!(restored.files, 5);
    let fresh_game = paths.instance_game_dir("fresh");
    assert_eq!(
        fs::read_to_string(fresh_game.join("options.txt")).unwrap(),
        "fov:1.0\n"
    );
    assert_eq!(
        fs::read_to_string(fresh_game.join("config/sodium/options.json")).unwrap(),
        "{}"
    );
    assert!(fresh_game.join("defaultconfigs/empty").is_dir());
    assert!(!fresh_game.join("mods/sodium.jar").exists());
    assert!(!fresh_game.join("saves/MyWorld").exists());

    let existing_game = paths.instance_game_dir("existing");
    fs::create_dir_all(existing_game.join("config")).unwrap();
    fs::write(existing_game.join("options.txt"), "old-options").unwrap();
    fs::write(existing_game.join("config/keep-me.toml"), "keep").unwrap();
    let conflicts = config_restore_conflicts(&paths, "my-settings", "existing").unwrap();
    assert_eq!(conflicts, vec!["options.txt".to_owned()]);

    restore_config(&paths, "my-settings", "existing").unwrap();
    assert_eq!(
        fs::read_to_string(existing_game.join("options.txt")).unwrap(),
        "fov:1.0\n"
    );
    assert_eq!(
        fs::read_to_string(existing_game.join("config/keep-me.toml")).unwrap(),
        "keep"
    );

    remove_config_backup(&paths, "my-settings").unwrap();
    assert!(list_config_backups(&paths).unwrap().is_empty());
    assert!(matches!(
        remove_config_backup(&paths, "my-settings"),
        Err(Error::NotFound {
            what: "config backup",
            ..
        })
    ));
}

#[test]
fn config_restore_rejects_path_traversal_archive() {
    let dir = common::fresh_dir("backup_config_traversal");
    let paths = Paths::new(&dir);
    seed_instance(&paths, "target");
    fs::create_dir_all(paths.config_backups_dir()).unwrap();
    let bad_zip = common::zip_bytes(&[("../escape.txt", "boom")]);
    fs::write(paths.config_backups_dir().join("evil.zip"), bad_zip).unwrap();

    assert!(matches!(
        config_restore_conflicts(&paths, "evil", "target"),
        Err(Error::UnsafePath(_))
    ));
    assert!(matches!(
        restore_config(&paths, "evil", "target"),
        Err(Error::UnsafePath(_))
    ));
    assert!(!paths.instance_dir("target").join("escape.txt").exists());
}
