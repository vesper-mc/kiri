#![cfg(unix)]

mod common;

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    thread,
    time::{Duration, Instant},
};

use common::*;
use kiri_cli::stop_request::{INTERRUPTED, TERMINATED};

const DEADLINE: Duration = Duration::from_secs(20);
const SAVES_WHEN_STOPPED: &str = "trap 'sleep 0.3; echo x > saved; exit 0' TERM\necho x > started\ntries=0\nwhile [ ! -e finish ] && [ $tries -lt 600 ]; do sleep 0.05; tries=$((tries + 1)); done";
const IGNORES_REQUESTS: &str = "trap '' TERM INT\necho x > started\ntries=0\nwhile [ $tries -lt 600 ]; do sleep 0.05; tries=$((tries + 1)); done";

fn game_file(data_home: &Path, name: &str) -> PathBuf {
    let instance = stored(
        &kiri_core::paths::Paths::new(data_home.join("kiri")),
        "main",
    );
    kiri_core::paths::Paths::new(data_home.join("kiri"))
        .instance_dir(&instance.id)
        .join(".minecraft")
        .join(name)
}

fn wait_until(what: &str, condition: impl Fn() -> bool) {
    let deadline = Instant::now() + DEADLINE;
    while !condition() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        thread::sleep(Duration::from_millis(10));
    }
}

fn start_game(test: &str, java_body: &str, settings: &[&[&str]]) -> (PathBuf, Child) {
    let data_home = data_home_with_installable_version(test);
    let java = write_script(&data_home, "java", java_body);
    create_instance_with_java(&data_home, java.to_str().unwrap(), settings);
    let kiri = Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(["launch", "main"])
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let started = game_file(&data_home, "started");
    wait_until("the game", || started.is_file());
    (data_home, kiri)
}

fn send_signal(kiri: &Child, signal: &str) {
    let sent = Command::new("kill")
        .args([signal, &kiri.id().to_string()])
        .status()
        .unwrap();
    assert!(sent.success());
}

fn end(kiri: Child) -> Output {
    kiri.wait_with_output().unwrap()
}

#[test]
fn a_terminated_kiri_lets_the_game_save_first() {
    let (data_home, kiri) = start_game("cli-stop-terminate", SAVES_WHEN_STOPPED, &[]);

    send_signal(&kiri, "-TERM");
    let output = end(kiri);

    assert_eq!(output.status.code(), Some(TERMINATED));
    assert!(stderr(&output).contains("stopping the game"));
    assert!(game_file(&data_home, "saved").is_file());
}

#[test]
fn an_interrupted_kiri_lets_the_game_save_first() {
    let (data_home, kiri) = start_game("cli-stop-interrupt", SAVES_WHEN_STOPPED, &[]);

    send_signal(&kiri, "-INT");
    let output = end(kiri);

    assert_eq!(output.status.code(), Some(INTERRUPTED));
    assert!(stderr(&output).contains("cancelled"));
    assert!(game_file(&data_home, "saved").is_file());
}

#[test]
fn a_second_interrupt_kills_a_stuck_game() {
    let (_, mut kiri) = start_game("cli-stop-twice", IGNORES_REQUESTS, &[]);
    let mut messages = BufReader::new(kiri.stderr.take().unwrap()).lines();

    send_signal(&kiri, "-INT");
    assert!(messages.any(|line| line.unwrap().contains("press Ctrl-C again")));
    send_signal(&kiri, "-INT");
    let killed = Instant::now();
    let output = end(kiri);

    assert_eq!(output.status.code(), Some(INTERRUPTED));
    assert!(killed.elapsed() < Duration::from_secs(10));
}

#[test]
fn a_game_behind_a_waiting_wrapper_is_stopped_too() {
    let test = "cli-stop-wrapper";
    let wrapper = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{test}-wrapper"));
    fs::create_dir_all(&wrapper).unwrap();
    let wrapper = write_script(&wrapper, "wrapper", "\"$@\"\necho done");
    let (data_home, kiri) = start_game(
        test,
        SAVES_WHEN_STOPPED,
        &[&["wrapper", wrapper.to_str().unwrap()]],
    );

    send_signal(&kiri, "-TERM");
    let output = end(kiri);

    assert_eq!(output.status.code(), Some(TERMINATED));
    assert!(game_file(&data_home, "saved").is_file());
}

#[test]
fn a_game_that_outlives_kiri_still_counts_as_running() {
    let (data_home, mut kiri) = start_game("cli-stop-killed", SAVES_WHEN_STOPPED, &[]);
    let change = || kiri_in(&data_home, &["options", "set", "main", "fov", "1"]);

    send_signal(&kiri, "-KILL");
    kiri.wait().unwrap();
    let refused = change();
    fs::write(game_file(&data_home, "finish"), "").unwrap();

    assert!(
        stderr(&refused).contains("instance main is running; close the game first"),
        "{}",
        stderr(&refused)
    );
    wait_until("the game to end", || change().status.success());
}

#[test]
fn a_shell_waiting_for_input_ends_when_terminated() {
    let data_home = data_home_with_manifest("cli-stop-shell");
    let mut kiri = Command::new(env!("CARGO_BIN_EXE_kiri"))
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = kiri.stdin.take().unwrap();
    input.write_all(b"versions\n").unwrap();
    let mut listed = String::new();
    BufReader::new(kiri.stdout.as_mut().unwrap())
        .read_line(&mut listed)
        .unwrap();

    send_signal(&kiri, "-TERM");

    assert_eq!(kiri.wait().unwrap().code(), Some(TERMINATED));
}
