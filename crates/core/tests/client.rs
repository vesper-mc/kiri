mod common;

use std::{
    fs,
    path::{Path, PathBuf},
};

use kiri_core::{
    Error,
    client::{self, prepare_directory},
    game_lock::hold_client,
    instance::Instance,
    paths::Paths,
};

fn write(file: &Path, contents: &str) {
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, contents).unwrap();
}

fn setup(test: &str) -> (Paths, Instance, PathBuf) {
    let paths = Paths::new(common::fresh_dir(test));
    let instance = Instance::new("main", "1.20.1");
    let game_dir = paths.instance_game_dir(&instance.id);
    write(&game_dir.join("options.txt"), "fov:1.0");
    write(&game_dir.join("mods/sodium.jar"), "sodium");
    write(&game_dir.join("config/sodium.json"), "{}");
    write(&game_dir.join("saves/world/level.dat"), "level");
    write(&game_dir.join("logs/latest.log"), "log");
    (paths, instance, game_dir)
}

fn read(directory: &Path, file: &str) -> String {
    fs::read_to_string(directory.join(file)).unwrap()
}

#[test]
fn a_new_client_starts_with_the_settings_and_mods_but_no_worlds_or_logs() {
    let (paths, instance, _) = setup("client-new");

    let alice = prepare_directory(&paths, &instance, "Alice").unwrap();

    assert_eq!(
        alice,
        paths.instance_client_dir(&instance.id, "Alice").unwrap()
    );
    assert_eq!(read(&alice, "options.txt"), "fov:1.0");
    assert_eq!(read(&alice, "mods/sodium.jar"), "sodium");
    assert_eq!(read(&alice, "config/sodium.json"), "{}");
    assert!(!alice.join("saves").exists());
    assert!(!alice.join("logs").exists());
}

#[test]
fn a_client_keeps_its_settings_and_follows_the_mods_of_the_instance() {
    let (paths, instance, game_dir) = setup("client-again");
    let alice = prepare_directory(&paths, &instance, "Alice").unwrap();
    write(&alice.join("options.txt"), "fov:0.5");
    write(&alice.join("logs/latest.log"), "from Alice");
    fs::remove_file(game_dir.join("mods/sodium.jar")).unwrap();
    write(&game_dir.join("mods/lithium.jar"), "lithium");

    prepare_directory(&paths, &instance, "Alice").unwrap();

    assert_eq!(read(&alice, "options.txt"), "fov:0.5");
    assert_eq!(read(&alice, "logs/latest.log"), "from Alice");
    assert_eq!(read(&alice, "mods/lithium.jar"), "lithium");
    assert!(!alice.join("mods/sodium.jar").exists());
}

#[test]
fn clients_do_not_share_files() {
    let (paths, instance, game_dir) = setup("client-several");
    let alice = prepare_directory(&paths, &instance, "Alice").unwrap();
    let bob = prepare_directory(&paths, &instance, "Bob").unwrap();

    write(&alice.join("options.txt"), "fov:0.5");

    assert_eq!(read(&bob, "options.txt"), "fov:1.0");
    assert_eq!(read(&game_dir, "options.txt"), "fov:1.0");
}

#[test]
fn an_interrupted_first_copy_is_started_over() {
    let (paths, instance, _) = setup("client-interrupted");
    let directory = paths.instance_client_dir(&instance.id, "Alice").unwrap();
    write(&kiri_fs::with_suffix(&directory, ".new").join("half"), "");

    let alice = prepare_directory(&paths, &instance, "Alice").unwrap();

    assert_eq!(read(&alice, "options.txt"), "fov:1.0");
    assert!(!alice.join("half").exists());
}

#[test]
fn a_name_that_leaves_the_directory_is_refused() {
    let (paths, instance, _) = setup("client-unsafe");

    assert!(prepare_directory(&paths, &instance, "../Alice").is_err());
}

#[test]
fn list_returns_sorted_clients_and_ignores_staging_locks_and_hidden_entries() {
    let (paths, instance, _) = setup("client-list");
    assert!(client::list(&paths, &instance.id).unwrap().is_empty());

    prepare_directory(&paths, &instance, "Bob").unwrap();
    prepare_directory(&paths, &instance, "Alice").unwrap();
    let clients_dir = paths.instance_clients_dir(&instance.id);
    fs::create_dir_all(clients_dir.join("Ghost.new")).unwrap();
    fs::create_dir_all(clients_dir.join(".hidden")).unwrap();
    fs::write(clients_dir.join("Alice.lock"), "").unwrap();

    assert_eq!(
        client::list(&paths, &instance.id).unwrap(),
        vec!["Alice".to_owned(), "Bob".to_owned()]
    );
}

#[test]
fn directory_checks_existence_staging_suffix_and_path_safety() {
    let (paths, instance, _) = setup("client-directory");
    let alice = prepare_directory(&paths, &instance, "Alice").unwrap();
    let clients_dir = paths.instance_clients_dir(&instance.id);
    fs::create_dir_all(clients_dir.join("Ghost.new")).unwrap();

    assert_eq!(
        client::directory(&paths, &instance.id, "Alice").unwrap(),
        alice
    );
    assert!(matches!(
        client::directory(&paths, &instance.id, "Missing"),
        Err(Error::NotFound { what: "client", .. })
    ));
    assert!(matches!(
        client::directory(&paths, &instance.id, "Ghost.new"),
        Err(Error::NotFound { what: "client", .. })
    ));
    assert!(matches!(
        client::directory(&paths, &instance.id, "../Alice"),
        Err(Error::UnsafePath(_))
    ));
}

#[test]
fn remove_deletes_idle_clients_and_refuses_missing_or_running_ones() {
    let (paths, instance, _) = setup("client-remove");
    assert!(matches!(
        client::remove(&paths, &instance, "Missing"),
        Err(Error::NotFound { what: "client", .. })
    ));
    assert!(!paths.instance_clients_dir(&instance.id).exists());

    let alice = prepare_directory(&paths, &instance, "Alice").unwrap();
    let bob = prepare_directory(&paths, &instance, "Bob").unwrap();
    let alice_lock = hold_client(&paths, &instance, "Alice").unwrap();

    assert!(matches!(
        client::remove(&paths, &instance, "Alice"),
        Err(Error::ClientRunning { .. })
    ));
    assert!(alice.is_dir());

    client::remove(&paths, &instance, "Bob").unwrap();
    assert!(!bob.exists());
    assert!(
        !paths
            .instance_client_lock(&instance.id, "Bob")
            .unwrap()
            .exists()
    );
    assert!(paths.instance_clients_dir(&instance.id).is_dir());

    drop(alice_lock);
    client::remove(&paths, &instance, "Alice").unwrap();
    assert!(!alice.exists());
    assert!(
        !paths
            .instance_client_lock(&instance.id, "Alice")
            .unwrap()
            .exists()
    );
    assert!(!paths.instance_clients_dir(&instance.id).exists());
}
