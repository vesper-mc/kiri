use std::fs;

use kiri_cli::{
    command::{
        action::{Action, ClientAction},
        build,
        candidates::Candidates,
        client,
    },
    context::Context,
};
use kiri_core::{
    client as core_client, game_lock::hold_client, instance::Instance, paths::Paths,
    registry::instance::InstanceRegistry,
};
use kiri_registry::PersistedRegistry;

use crate::{action, common::data_home_with_manifest};

fn seed_instance(paths: &Paths, name: &str) -> Instance {
    let mut registry = InstanceRegistry::load(paths).unwrap();
    let instance = Instance::new(name, "1.20.1");
    registry.add(instance.clone()).unwrap();
    instance
}

#[test]
fn client_commands_parse_with_aliases_and_yes_flag() {
    assert_eq!(
        action("client list main"),
        Action::Client(ClientAction::List {
            instance: "main".to_owned(),
        })
    );
    assert_eq!(
        action("clients ls main"),
        Action::Client(ClientAction::List {
            instance: "main".to_owned(),
        })
    );
    assert_eq!(
        action("client remove main Alice"),
        Action::Client(ClientAction::Remove {
            instance: "main".to_owned(),
            client: "Alice".to_owned(),
            yes: false,
        })
    );
    assert_eq!(
        action("client rm main Alice --yes"),
        Action::Client(ClientAction::Remove {
            instance: "main".to_owned(),
            client: "Alice".to_owned(),
            yes: true,
        })
    );
    assert_eq!(
        action("client del main Alice -y"),
        Action::Client(ClientAction::Remove {
            instance: "main".to_owned(),
            client: "Alice".to_owned(),
            yes: true,
        })
    );
}

#[test]
fn client_remove_suggests_existing_clients() {
    let dir = data_home_with_manifest("cli_client_suggestions").join("kiri");
    let paths = Paths::new(&dir);
    let instance = seed_instance(&paths, "main");
    fs::create_dir_all(paths.instance_game_dir(&instance.id)).unwrap();
    core_client::prepare_directory(&paths, &instance, "Bob").unwrap();
    core_client::prepare_directory(&paths, &instance, "Alice").unwrap();

    let candidates = Candidates::load(paths);
    let items: Vec<String> = build()
        .suggest(&candidates, "client remove main ", 19)
        .items
        .into_iter()
        .map(|item| item.text)
        .collect();

    assert_eq!(items, vec!["Alice", "Bob"]);
}

#[test]
fn client_execute_lists_removes_and_refuses_running_or_missing_clients() {
    let dir = data_home_with_manifest("cli_client_execute").join("kiri");
    let paths = Paths::new(&dir);
    let instance = seed_instance(&paths, "main");
    let context = Context::new(paths.clone());

    client::execute(
        &context,
        ClientAction::List {
            instance: "main".to_owned(),
        },
    )
    .unwrap();
    assert!(
        client::execute(
            &context,
            ClientAction::Remove {
                instance: "main".to_owned(),
                client: "Missing".to_owned(),
                yes: true,
            },
        )
        .is_err()
    );

    core_client::prepare_directory(&paths, &instance, "Alice").unwrap();
    client::execute(
        &context,
        ClientAction::List {
            instance: "main".to_owned(),
        },
    )
    .unwrap();

    let lock = hold_client(&paths, &instance, "Alice").unwrap();
    assert!(
        client::execute(
            &context,
            ClientAction::Remove {
                instance: "main".to_owned(),
                client: "Alice".to_owned(),
                yes: true,
            },
        )
        .is_err()
    );
    drop(lock);

    client::execute(
        &context,
        ClientAction::Remove {
            instance: "main".to_owned(),
            client: "Alice".to_owned(),
            yes: true,
        },
    )
    .unwrap();
    assert!(core_client::list(&paths, &instance.id).unwrap().is_empty());
}
