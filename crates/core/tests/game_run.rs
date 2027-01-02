#![cfg(unix)]

mod common;

use std::{
    collections::BTreeMap,
    fs,
    path::PathBuf,
    process::Stdio,
    thread,
    time::{Duration, Instant},
};

use kiri_core::{
    Error, game_lock::require_stopped, game_run::ReservedRun, instance::Instance, java,
    launch::LaunchCommand, paths::Paths, registry::instance::InstanceRegistry, running,
};
use kiri_registry::PersistedRegistry;

const PATIENT: Duration = Duration::from_secs(10);

fn instance(paths: &Paths) -> Instance {
    let instance = Instance::new("main", "1.20.1");
    InstanceRegistry::load(paths)
        .unwrap()
        .add(instance.clone())
        .unwrap();
    instance
}

fn command(paths: &Paths, executable: &str) -> LaunchCommand {
    LaunchCommand {
        executable: PathBuf::from(executable),
        arguments: vec!["-c".to_owned(), "exit 0".to_owned()],
        working_directory: paths.root().to_owned(),
        env: BTreeMap::new(),
    }
}

fn leftover_run_files(paths: &Paths) -> usize {
    fs::read_dir(paths.runs()).unwrap().count()
}

/// A process that another test starts inherits open locks until it executes its program.
fn once_released<T>(attempt: impl Fn() -> kiri_core::Result<T>) -> T {
    let deadline = Instant::now() + PATIENT;
    loop {
        match attempt() {
            Ok(value) => return value,
            Err(error) if Instant::now() >= deadline => panic!("still locked: {error}"),
            Err(_) => thread::sleep(Duration::from_millis(5)),
        }
    }
}

#[test]
fn a_reserved_instance_cannot_be_changed_until_the_reservation_ends() {
    let paths = Paths::new(common::fresh_dir("game-run-reserved"));
    let instance = instance(&paths);

    let reserved = ReservedRun::new(&paths, &instance, None).unwrap();
    assert!(matches!(
        require_stopped(&paths, &instance),
        Err(Error::InstanceRunning { .. })
    ));
    drop(reserved);

    once_released(|| require_stopped(&paths, &instance));
    assert_eq!(leftover_run_files(&paths), 0);
}

#[tokio::test]
async fn a_started_game_is_listed_until_it_is_dropped() {
    let paths = Paths::new(common::fresh_dir("game-run-started"));
    let instance = instance(&paths);
    let reserved = ReservedRun::new(&paths, &instance, None).unwrap();

    let mut game = reserved
        .start(&command(&paths, "/bin/sh"), Stdio::null)
        .unwrap();
    assert_eq!(
        running::list(&paths).unwrap(),
        std::slice::from_ref(game.record())
    );
    game.process.wait().await.unwrap();
    drop(game);

    assert_eq!(leftover_run_files(&paths), 0);
}

#[tokio::test]
async fn a_game_that_cannot_start_names_the_program_and_leaves_no_run() {
    let paths = Paths::new(common::fresh_dir("game-run-cannot-start"));
    let instance = instance(&paths);
    let reserved = ReservedRun::new(&paths, &instance, None).unwrap();

    let started = reserved.start(&command(&paths, "/no/such/java"), Stdio::null);

    let Err(error) = started else {
        panic!("a missing program was started");
    };
    assert_eq!(error.to_string(), "cannot start /no/such/java");
    assert_eq!(leftover_run_files(&paths), 0);
    once_released(|| require_stopped(&paths, &instance));
}

#[test]
fn no_runtime_can_be_removed_while_a_launch_is_prepared() {
    let paths = Paths::new(common::fresh_dir("game-run-runtime"));
    let instance = instance(&paths);
    fs::create_dir_all(paths.runtime("java-runtime-delta")).unwrap();

    let reserved = ReservedRun::new(&paths, &instance, None).unwrap();
    assert!(java::remove(&paths, "java-runtime-delta").is_err());
    assert!(paths.runtime("java-runtime-delta").is_dir());
    drop(reserved);

    once_released(|| java::remove(&paths, "java-runtime-delta"));
    assert!(!paths.runtime("java-runtime-delta").exists());
}
