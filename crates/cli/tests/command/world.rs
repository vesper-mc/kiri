use kiri_cli::command::action::{Action, WorldAction};

use crate::action;

#[test]
fn world_commands_parse() {
    let (instance, world) = ("main".to_owned(), "My World".to_owned());
    [
        (
            "world list main",
            WorldAction::List {
                instance: instance.clone(),
            },
        ),
        (
            "world import main map.zip",
            WorldAction::Import {
                instance: instance.clone(),
                source: "map.zip".into(),
                name: None,
            },
        ),
        (
            "world export main \"My World\" out.zip",
            WorldAction::Export {
                instance: instance.clone(),
                world: world.clone(),
                output: Some("out.zip".into()),
            },
        ),
        (
            "world copy main \"My World\" pvp Copy",
            WorldAction::Copy {
                instance: instance.clone(),
                world: world.clone(),
                target: "pvp".to_owned(),
                name: Some("Copy".to_owned()),
            },
        ),
        (
            "world rename main \"My World\" New",
            WorldAction::Rename {
                instance: instance.clone(),
                world: world.clone(),
                name: "New".to_owned(),
            },
        ),
        (
            "world remove main \"My World\" --yes",
            WorldAction::Remove {
                instance,
                world,
                yes: true,
            },
        ),
    ]
    .into_iter()
    .for_each(|(input, expected)| assert_eq!(action(input), Action::World(expected)));
}
