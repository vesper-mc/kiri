use std::{
    fs,
    os::{fd::AsRawFd, unix::fs::PermissionsExt},
    path::PathBuf,
};

use kiri_core::launch::console::ConsoleSocket;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
};

use crate::common::fresh_dir;

fn socket_file(dir: &std::path::Path, socket: &ConsoleSocket) -> PathBuf {
    let (variable, name) = socket.env();
    assert_eq!(variable, "KIRI_CONSOLE_SOCKET");
    dir.join(name)
}

#[tokio::test]
async fn the_game_connects_through_the_file_named_in_its_environment() {
    let dir = fresh_dir("console-connect");
    let socket = ConsoleSocket::open(&dir).unwrap();
    let mut game = UnixStream::connect(socket_file(&dir, &socket))
        .await
        .unwrap();

    let mut kiri = socket.accept().await.unwrap();

    kiri.write_all(b"quit\n").await.unwrap();
    drop(kiri);
    let mut received = String::new();
    game.read_to_string(&mut received).await.unwrap();
    assert_eq!(received, "quit\n");
}

#[tokio::test]
async fn only_the_user_can_use_the_socket() {
    let dir = fresh_dir("console-permissions");
    let socket = ConsoleSocket::open(&dir).unwrap();

    let mode = fs::metadata(socket_file(&dir, &socket))
        .unwrap()
        .permissions()
        .mode();

    assert_eq!(mode & 0o777, 0o600);
}

#[tokio::test]
async fn the_file_is_gone_once_connected_or_dropped() {
    let dir = fresh_dir("console-file");
    let dropped = ConsoleSocket::open(&dir).unwrap();
    let file = socket_file(&dir, &dropped);
    drop(dropped);
    assert!(!file.exists());

    let accepted = ConsoleSocket::open(&dir).unwrap();
    let _game = UnixStream::connect(&file).await.unwrap();
    let _kiri = accepted.accept().await.unwrap();
    assert!(!file.exists());
}

#[tokio::test]
async fn a_file_left_by_a_killed_kiri_is_replaced() {
    let dir = fresh_dir("console-leftover");
    let file = socket_file(&dir, &ConsoleSocket::open(&dir).unwrap());
    fs::write(&file, "").unwrap();

    let _socket = ConsoleSocket::open(&dir).unwrap();

    assert!(UnixStream::connect(&file).await.is_ok());
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_long_game_directory_is_no_obstacle() {
    let dir = fresh_dir("console-long").join("directory".repeat(20));
    fs::create_dir(&dir).unwrap();
    let socket = ConsoleSocket::open(&dir).unwrap();
    let file = socket_file(&dir, &socket);
    let opened = fs::File::open(&dir).unwrap();
    let short = format!("/proc/self/fd/{}/{}", opened.as_raw_fd(), socket.env().1);

    let _game = UnixStream::connect(short).await.unwrap();

    assert!(socket.accept().await.is_ok());
    assert!(!file.exists());
}
