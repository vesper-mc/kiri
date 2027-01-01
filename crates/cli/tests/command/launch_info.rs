use std::path::Path;

use kiri_cli::command::launch_info::LaunchInfo;
use kiri_core::instance::Instance;
use serde_json::json;

#[test]
fn a_plain_launch_names_the_java_process_and_its_files() {
    let instance = Instance::new("main", "1.20.1");
    let game_directory = Path::new("game");

    let info = LaunchInfo::new(&instance, 42, game_directory);

    assert_eq!(
        serde_json::to_value(&info).unwrap(),
        json!({
            "instance": "main",
            "pid": 42,
            "process": "java",
            "gameDirectory": "game",
            "logFile": game_directory.join("logs").join("latest.log"),
        })
    );
}

#[test]
fn a_wrapped_launch_says_that_the_process_is_the_wrapper() {
    let instance = Instance {
        wrapper_command: vec!["gamemoderun".to_owned()],
        ..Instance::new("main", "1.20.1")
    };

    let info = LaunchInfo::new(&instance, 42, Path::new("game"));

    assert_eq!(serde_json::to_value(&info).unwrap()["process"], "wrapper");
}

#[test]
fn a_background_launch_includes_run_metadata() {
    let instance = Instance::new("main", "1.20.1");
    let game_directory = Path::new("game");
    let output_log = Path::new("runs/r1.log");

    let info = LaunchInfo::background(
        &instance,
        "r1",
        99,
        Some("Alice"),
        game_directory,
        output_log,
    );

    assert_eq!(
        serde_json::to_value(&info).unwrap(),
        json!({
            "id": "r1",
            "instance": "main",
            "client": "Alice",
            "pid": 99,
            "process": "java",
            "background": true,
            "gameDirectory": "game",
            "logFile": game_directory.join("logs").join("latest.log"),
            "outputLog": "runs/r1.log",
        })
    );
}
