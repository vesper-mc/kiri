mod common;

use kiri_core::{
    Error,
    game_lock::{hold_client, hold_while_running, require_stopped},
    instance::Instance,
    paths::Paths,
    registry::instance::InstanceRegistry,
};
use kiri_registry::PersistedRegistry;

fn instance(test: &str) -> (Paths, Instance) {
    let paths = Paths::new(common::fresh_dir(test));
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    registry.add(Instance::new("main", "1.20.1")).unwrap();
    let stored = common::stored(&paths, "main");
    (paths, stored)
}

#[test]
fn a_running_instance_is_reported_until_every_game_has_ended() {
    let (paths, instance) = instance("game-lock-running");
    let first = hold_while_running(&paths, &instance).unwrap();
    let second = hold_while_running(&paths, &instance).unwrap();

    drop(first);
    assert!(matches!(
        require_stopped(&paths, &instance),
        Err(Error::InstanceRunning { name }) if name == "main"
    ));

    drop(second);
    assert!(require_stopped(&paths, &instance).is_ok());
}

#[test]
fn an_instance_being_changed_can_neither_start_nor_be_changed_again() {
    let (paths, instance) = instance("game-lock-busy");
    let _stopped = require_stopped(&paths, &instance).unwrap();

    assert!(matches!(
        hold_while_running(&paths, &instance),
        Err(Error::InstanceBusy { .. })
    ));
    assert!(matches!(
        require_stopped(&paths, &instance),
        Err(Error::InstanceBusy { .. })
    ));
}

#[test]
fn instances_run_independently() {
    let (paths, main) = instance("game-lock-independent");
    let mut registry = InstanceRegistry::load(&paths).unwrap();
    registry.add(Instance::new("other", "1.20.1")).unwrap();
    let _running = hold_while_running(&paths, &main).unwrap();

    assert!(require_stopped(&paths, &common::stored(&paths, "other")).is_ok());
}

#[test]
fn a_client_cannot_run_twice_but_beside_others() {
    let (paths, main) = instance("game-lock-client");
    let alice = hold_client(&paths, &main, "Alice").unwrap();

    assert!(hold_client(&paths, &main, "Bob").is_ok());
    assert!(matches!(
        hold_client(&paths, &main, "Alice"),
        Err(Error::ClientRunning { client, .. }) if client == "Alice"
    ));

    drop(alice);
    assert!(hold_client(&paths, &main, "Alice").is_ok());
}
