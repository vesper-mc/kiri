use std::{fs, path::PathBuf};

use kiri_cli::{
    command::{
        action::{Action, ModpackAction},
        build,
        modpack::execute,
    },
    context::Context,
};
use kiri_core::{instance::Instance, paths::Paths, registry::instance::InstanceRegistry};
use kiri_mods::modpack::inspect;
use kiri_registry::PersistedRegistry;

use super::{action, common::data_home_with_manifest, suggested};

#[test]
fn modpack_commands_parse_all_subcommands() {
    assert_eq!(
        action("modpack import /tmp/pack.mrpack"),
        Action::Modpack(ModpackAction::Import {
            file: PathBuf::from("/tmp/pack.mrpack"),
            name: None,
        })
    );
    assert_eq!(
        action("modpack import /tmp/pack.mrpack custom-name"),
        Action::Modpack(ModpackAction::Import {
            file: PathBuf::from("/tmp/pack.mrpack"),
            name: Some("custom-name".to_owned()),
        })
    );
    assert_eq!(
        action("modpack export main"),
        Action::Modpack(ModpackAction::Export {
            instance: "main".to_owned(),
            output: None,
        })
    );
    assert_eq!(
        action("modpack export main /tmp/out.mrpack"),
        Action::Modpack(ModpackAction::Export {
            instance: "main".to_owned(),
            output: Some(PathBuf::from("/tmp/out.mrpack")),
        })
    );
    assert_eq!(
        action("modpack search fabulously optimized"),
        Action::Modpack(ModpackAction::Search {
            query: "fabulously optimized".to_owned(),
        })
    );
    assert_eq!(
        action("modpack install fabulously-optimized"),
        Action::Modpack(ModpackAction::Install {
            project: "fabulously-optimized".to_owned(),
            name: None,
        })
    );
    assert_eq!(
        action("modpack install fabulously-optimized fo"),
        Action::Modpack(ModpackAction::Install {
            project: "fabulously-optimized".to_owned(),
            name: Some("fo".to_owned()),
        })
    );
}

#[test]
fn modpack_suggests_subcommands_and_instances() {
    assert_eq!(
        suggested("modpack "),
        vec!["export", "import", "install", "search"]
    );
    assert_eq!(suggested("modpack export "), vec!["main", "play"]);
    assert!(build().help_page(&super::candidates(), "modpack").is_ok());
}

#[tokio::test]
async fn modpack_export_writes_archive_for_existing_instance() {
    let dir = data_home_with_manifest("cli_modpack_export");
    let paths = Paths::new(&dir);
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    registry
        .add(Instance {
            name: "demo".to_owned(),
            version: "1.20.1".to_owned(),
            ..Instance::default()
        })
        .unwrap();
    let game_dir = paths.instance_game_dir("demo");
    fs::create_dir_all(game_dir.join("config")).unwrap();
    fs::write(game_dir.join("config/sample.cfg"), b"hello").unwrap();

    let output = dir.join("demo.mrpack");
    let context = Context::new(paths);
    execute(
        &context,
        ModpackAction::Export {
            instance: "demo".to_owned(),
            output: Some(output.clone()),
        },
    )
    .await
    .unwrap();

    let info = inspect(&output).unwrap();
    assert_eq!(info.index.name, "demo");
    assert_eq!(info.mc_version, "1.20.1");
    assert_eq!(info.loader, None);
}
