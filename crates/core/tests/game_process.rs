#![cfg(unix)]

mod common;

use std::{
    collections::BTreeMap,
    os::unix::process::ExitStatusExt,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use kiri_core::{game_process::GameProcess, launch::LaunchCommand};
use kiri_fs::FileLock;
use tokio::{
    io::{AsyncBufReadExt, BufReader},
    process::ChildStdout,
};

const PATIENT: Duration = Duration::from_secs(20);
const SIGKILL: i32 = 9;
const LOCKS: [&str; 2] = ["running", "client"];

fn spawn_script(dir: &Path, body: &str) -> GameProcess {
    let command = LaunchCommand {
        executable: PathBuf::from("/bin/sh"),
        arguments: vec!["-c".to_owned(), body.to_owned()],
        working_directory: dir.to_owned(),
        env: BTreeMap::from([("GREETING".to_owned(), "hello".to_owned())]),
    };
    let locks = LOCKS.map(|name| FileLock::shared(dir.join(name)).unwrap());
    GameProcess::spawn(&command, locks.into(), Stdio::piped).unwrap()
}

async fn first_line(stdout: ChildStdout) -> String {
    BufReader::new(stdout)
        .lines()
        .next_line()
        .await
        .unwrap()
        .unwrap()
}

#[tokio::test]
async fn a_game_runs_in_its_directory_with_its_environment() {
    let dir = common::fresh_dir("game-process-environment");
    let mut game = spawn_script(&dir, "echo $GREETING; echo x > here; exit 3");

    assert_eq!(first_line(game.take_stdout().unwrap()).await, "hello");
    assert_eq!(game.wait().await.unwrap().code(), Some(3));
    assert!(dir.join("here").is_file());
}

#[tokio::test]
async fn the_id_is_the_one_of_the_started_process() {
    let dir = common::fresh_dir("game-process-id");
    let mut game = spawn_script(&dir, "echo $$");
    let id = game.id().unwrap();

    assert_eq!(
        first_line(game.take_stdout().unwrap()).await,
        id.to_string()
    );
    game.wait().await.unwrap();
    assert_eq!(game.id(), None);
}

#[tokio::test]
async fn a_stopped_game_can_finish_saving() {
    let dir = common::fresh_dir("game-process-saves");
    let mut game = spawn_script(
        &dir,
        "trap 'sleep 0.3; echo x > saved; exit 0' TERM; echo ready; while :; do sleep 0.05; done",
    );
    first_line(game.take_stdout().unwrap()).await;

    let status = game.stop(PATIENT).await.unwrap();

    assert!(status.success());
    assert!(dir.join("saved").is_file());
}

#[tokio::test]
async fn a_game_that_does_not_exit_in_time_is_killed() {
    let dir = common::fresh_dir("game-process-stuck");
    let mut game = spawn_script(
        &dir,
        "trap '' TERM; echo ready; while :; do sleep 0.05; done",
    );
    first_line(game.take_stdout().unwrap()).await;

    let status = game.stop(Duration::from_millis(200)).await.unwrap();

    assert_eq!(status.signal(), Some(SIGKILL));
}

#[tokio::test]
async fn stopping_or_killing_an_ended_game_reports_how_it_ended() {
    let dir = common::fresh_dir("game-process-ended");
    let mut game = spawn_script(&dir, "exit 3");
    game.wait().await.unwrap();

    assert_eq!(game.stop(PATIENT).await.unwrap().code(), Some(3));
    assert_eq!(game.kill().await.unwrap().code(), Some(3));
}

fn free_locks(dir: &Path) -> usize {
    LOCKS
        .iter()
        .filter(|name| FileLock::try_exclusive(dir.join(name)).unwrap().is_some())
        .count()
}

#[tokio::test]
async fn the_locks_are_free_once_the_game_is_gone() {
    let dir = common::fresh_dir("game-process-lock");
    let mut game = spawn_script(&dir, "echo ready; while :; do sleep 0.05; done");
    first_line(game.take_stdout().unwrap()).await;
    assert_eq!(free_locks(&dir), 0);

    game.kill().await.unwrap();
    drop(game);

    let freed = tokio::time::timeout(PATIENT, async {
        while free_locks(&dir) < LOCKS.len() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    });
    assert!(freed.await.is_ok());
}
