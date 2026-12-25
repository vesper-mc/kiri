#![cfg(unix)]

#[path = "console/answer.rs"]
mod answer;
#[path = "console/commands.rs"]
mod commands;
mod common;
#[cfg(target_os = "linux")]
#[path = "console/prompt.rs"]
mod prompt;
#[path = "console/view.rs"]
mod view;

use std::{
    fs,
    io::{self, Cursor, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{Arc, Mutex},
    time::Duration,
};

use common::*;
use kiri_cli::console::{connect, read_lines};
use kiri_core::launch::console::ConsoleSocket;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::oneshot,
    time::timeout,
};

const PATIENT: Duration = Duration::from_secs(20);

#[derive(Clone, Default)]
struct Answers(Arc<Mutex<Vec<u8>>>);

impl Write for Answers {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Answers {
    fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }
}

fn game_directory(test: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(test);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

async fn game_side(dir: &Path, socket: &ConsoleSocket) -> UnixStream {
    UnixStream::connect(dir.join(socket.env().1)).await.unwrap()
}

#[tokio::test]
async fn lines_go_in_and_answers_come_out_until_the_game_closes() {
    let dir = game_directory("cli-console-relay");
    let socket = ConsoleSocket::open(&dir).unwrap();
    let mut game = game_side(&dir, &socket).await;
    let answers = Answers::default();
    let (_running, game_ended) = oneshot::channel();
    let commands = read_lines(Cursor::new("state\nquit"));
    let relay = tokio::spawn(connect(socket, commands, answers.clone(), game_ended));

    let mut received = [0; 11];
    game.read_exact(&mut received).await.unwrap();
    game.write_all(b"{\"id\":1}\n{\"id\":2}\n").await.unwrap();
    drop(game);

    timeout(PATIENT, relay).await.unwrap().unwrap().unwrap();
    assert_eq!(&received, b"state\nquit\n");
    assert_eq!(answers.text(), "{\"id\":1}\n{\"id\":2}\n");
}

#[tokio::test]
async fn a_game_that_ends_without_connecting_ends_the_console() {
    let dir = game_directory("cli-console-unconnected");
    let socket = ConsoleSocket::open(&dir).unwrap();
    let (running, game_ended) = oneshot::channel();
    let relay = connect(
        socket,
        read_lines(io::empty()),
        Answers::default(),
        game_ended,
    );
    drop(running);

    timeout(PATIENT, relay).await.unwrap().unwrap();
}

#[test]
fn a_console_launch_reserves_stdout_and_ends_with_the_game() {
    let data_home = data_home_with_installable_version("cli-console-launch");
    let java = write_script(
        &data_home,
        "java",
        "echo from the game; test -S \"$KIRI_CONSOLE_SOCKET\" && exit 7",
    );
    create_instance_with_java(&data_home, java.to_str().unwrap(), &[]);
    let mut kiri = Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(["launch", "main", "--headless"])
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let open_input = kiri.stdin.take();

    let output = kiri.wait_with_output().unwrap();

    drop(open_input);
    assert_eq!(output.status.code(), Some(7), "{}", stderr(&output));
    assert_eq!(stdout(&output), "");
    assert!(stderr(&output).contains("from the game"));
}

#[test]
fn a_shell_without_a_terminal_refuses_a_headless_game() {
    let data_home = data_home_with_manifest("cli-console-shell");

    let output = kiri_with_input(
        &data_home,
        "launch main --headless\nrun 1.20.1 --headless\nversions\n",
    );

    assert_eq!(stderr(&output).matches("outside the shell").count(), 2);
    assert!(stdout(&output).contains("release"));
}
