use std::fs;

use kiri_cli::{
    command::{
        action::{Action, BackupAction, ConfigBackupAction, WorldBackupAction},
        backup, build,
        candidates::Candidates,
    },
    context::Context,
};
use kiri_core::{
    backup::{backup_config, backup_world, list_config_backups, list_world_backups},
    instance::Instance,
    paths::Paths,
    registry::instance::InstanceRegistry,
};
use kiri_registry::PersistedRegistry;

use crate::{action, common::data_home_with_manifest};

fn seed_instance(paths: &Paths, name: &str) {
    let mut registry = InstanceRegistry::load(paths).unwrap();
    registry.add(Instance::new(name, "1.20.1")).unwrap();
}

#[test]
fn backup_world_subcommands_parse_with_optional_args_and_quotes() {
    assert_eq!(
        action("backup world create main \"New World\""),
        Action::Backup(BackupAction::World(WorldBackupAction::Create {
            instance: "main".to_owned(),
            world: "New World".to_owned(),
            name: None,
        }))
    );
    assert_eq!(
        action("backup world create main \"New World\" before-update"),
        Action::Backup(BackupAction::World(WorldBackupAction::Create {
            instance: "main".to_owned(),
            world: "New World".to_owned(),
            name: Some("before-update".to_owned()),
        }))
    );
    assert_eq!(
        action("backup world list main"),
        Action::Backup(BackupAction::World(WorldBackupAction::List {
            instance: "main".to_owned(),
            world: None,
        }))
    );
    assert_eq!(
        action("backup world list main Survival"),
        Action::Backup(BackupAction::World(WorldBackupAction::List {
            instance: "main".to_owned(),
            world: Some("Survival".to_owned()),
        }))
    );
    assert_eq!(
        action("backup world restore main \"New World\" snap --yes"),
        Action::Backup(BackupAction::World(WorldBackupAction::Restore {
            instance: "main".to_owned(),
            world: "New World".to_owned(),
            backup: "snap".to_owned(),
            yes: true,
        }))
    );
    assert_eq!(
        action("backup world remove main Survival snap"),
        Action::Backup(BackupAction::World(WorldBackupAction::Remove {
            instance: "main".to_owned(),
            world: "Survival".to_owned(),
            backup: "snap".to_owned(),
            yes: false,
        }))
    );
}

#[test]
fn backup_config_subcommands_parse() {
    assert_eq!(
        action("backup config"),
        Action::Backup(BackupAction::Config(ConfigBackupAction::List))
    );
    assert_eq!(
        action("backup config list"),
        Action::Backup(BackupAction::Config(ConfigBackupAction::List))
    );
    assert_eq!(
        action("backup config create main"),
        Action::Backup(BackupAction::Config(ConfigBackupAction::Create {
            instance: "main".to_owned(),
            name: None,
        }))
    );
    assert_eq!(
        action("backup config create main shared-opts"),
        Action::Backup(BackupAction::Config(ConfigBackupAction::Create {
            instance: "main".to_owned(),
            name: Some("shared-opts".to_owned()),
        }))
    );
    assert_eq!(
        action("backup config restore shared-opts fresh --yes"),
        Action::Backup(BackupAction::Config(ConfigBackupAction::Restore {
            backup: "shared-opts".to_owned(),
            instance: "fresh".to_owned(),
            yes: true,
        }))
    );
    assert_eq!(
        action("backup config remove shared-opts --yes"),
        Action::Backup(BackupAction::Config(ConfigBackupAction::Remove {
            backup: "shared-opts".to_owned(),
            yes: true,
        }))
    );
}

#[test]
fn backup_suggestions_include_live_and_deleted_worlds_and_backup_names() {
    let dir = data_home_with_manifest("cli_backup_suggestions").join("kiri");
    let paths = Paths::new(&dir);
    seed_instance(&paths, "main");
    let world_dir = paths
        .instance_saves_dir(&crate::common::stored(&paths, "main").id)
        .join("DeletedWorld");
    fs::create_dir_all(&world_dir).unwrap();
    fs::write(world_dir.join("level.dat"), "level").unwrap();
    backup_world(
        &paths,
        &crate::common::stored(&paths, "main"),
        "DeletedWorld",
        Some("snap-1"),
    )
    .unwrap();
    fs::remove_dir_all(&world_dir).unwrap();

    let live_world = paths
        .instance_saves_dir(&crate::common::stored(&paths, "main").id)
        .join("LiveWorld");
    fs::create_dir_all(&live_world).unwrap();
    fs::write(live_world.join("level.dat"), "level").unwrap();

    let game_dir = paths.instance_game_dir(&crate::common::stored(&paths, "main").id);
    fs::write(game_dir.join("options.txt"), "fov:0.5\n").unwrap();
    backup_config(
        &paths,
        &crate::common::stored(&paths, "main"),
        Some("base-config"),
    )
    .unwrap();

    let commands = build();
    let candidates = Candidates::load(paths);

    let create_worlds: Vec<String> = commands
        .suggest(&candidates, "backup world create main ", 25)
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert_eq!(create_worlds, vec!["LiveWorld"]);

    let restore_worlds: Vec<String> = commands
        .suggest(&candidates, "backup world restore main ", 26)
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert_eq!(restore_worlds, vec!["DeletedWorld", "LiveWorld"]);

    let world_backups: Vec<String> = commands
        .suggest(&candidates, "backup world restore main DeletedWorld ", 39)
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert_eq!(world_backups, vec!["snap-1"]);

    let config_backups: Vec<String> = commands
        .suggest(&candidates, "backup config restore ", 22)
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();
    assert_eq!(config_backups, vec!["base-config"]);
}

#[tokio::test]
async fn backup_execute_runs_world_and_config_lifecycles() {
    let dir = data_home_with_manifest("cli_backup_execute").join("kiri");
    let paths = Paths::new(&dir);
    seed_instance(&paths, "source");
    seed_instance(&paths, "target");

    let world_dir = paths
        .instance_saves_dir(&crate::common::stored(&paths, "source").id)
        .join("Survival");
    fs::create_dir_all(&world_dir).unwrap();
    fs::write(world_dir.join("level.dat"), "initial").unwrap();
    let game_dir = paths.instance_game_dir(&crate::common::stored(&paths, "source").id);
    fs::create_dir_all(game_dir.join("config")).unwrap();
    fs::write(game_dir.join("options.txt"), "lang:en_us\n").unwrap();
    fs::write(game_dir.join("config/mod.toml"), "enabled = true\n").unwrap();

    let context = Context::new(paths.clone());
    backup::execute(
        &context,
        BackupAction::World(WorldBackupAction::Create {
            instance: "source".to_owned(),
            world: "Survival".to_owned(),
            name: Some("snap".to_owned()),
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        list_world_backups(
            &paths,
            &crate::common::stored(&paths, "source").id,
            Some("Survival")
        )
        .unwrap()
        .len(),
        1
    );

    fs::write(world_dir.join("level.dat"), "changed").unwrap();
    backup::execute(
        &context,
        BackupAction::World(WorldBackupAction::Restore {
            instance: "source".to_owned(),
            world: "Survival".to_owned(),
            backup: "snap".to_owned(),
            yes: true,
        }),
    )
    .await
    .unwrap();
    assert_eq!(
        fs::read_to_string(world_dir.join("level.dat")).unwrap(),
        "initial"
    );

    backup::execute(
        &context,
        BackupAction::World(WorldBackupAction::List {
            instance: "source".to_owned(),
            world: None,
        }),
    )
    .await
    .unwrap();
    backup::execute(
        &context,
        BackupAction::World(WorldBackupAction::Remove {
            instance: "source".to_owned(),
            world: "Survival".to_owned(),
            backup: "snap".to_owned(),
            yes: true,
        }),
    )
    .await
    .unwrap();
    assert!(
        list_world_backups(&paths, &crate::common::stored(&paths, "source").id, None)
            .unwrap()
            .is_empty()
    );

    backup::execute(
        &context,
        BackupAction::Config(ConfigBackupAction::Create {
            instance: "source".to_owned(),
            name: Some("preset".to_owned()),
        }),
    )
    .await
    .unwrap();
    assert_eq!(list_config_backups(&paths).unwrap().len(), 1);
    backup::execute(&context, BackupAction::Config(ConfigBackupAction::List))
        .await
        .unwrap();

    backup::execute(
        &context,
        BackupAction::Config(ConfigBackupAction::Restore {
            backup: "preset".to_owned(),
            instance: "target".to_owned(),
            yes: true,
        }),
    )
    .await
    .unwrap();
    let target_game = paths.instance_game_dir(&crate::common::stored(&paths, "target").id);
    assert_eq!(
        fs::read_to_string(target_game.join("options.txt")).unwrap(),
        "lang:en_us\n"
    );
    assert_eq!(
        fs::read_to_string(target_game.join("config/mod.toml")).unwrap(),
        "enabled = true\n"
    );

    backup::execute(
        &context,
        BackupAction::Config(ConfigBackupAction::Remove {
            backup: "preset".to_owned(),
            yes: true,
        }),
    )
    .await
    .unwrap();
    assert!(list_config_backups(&paths).unwrap().is_empty());
}
