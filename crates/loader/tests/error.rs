use std::io;

use kiri_loader::Error;

#[test]
fn io_keeps_the_path_and_source() {
    let error = Error::io("a/b", io::Error::from(io::ErrorKind::NotFound));
    assert!(error.to_string().contains("a/b"));
}

#[test]
fn loader_unavailable_names_loader_and_game_version() {
    let error = Error::LoaderUnavailable {
        loader: "fabric",
        game_version: "1.20.1".to_owned(),
    };
    assert_eq!(
        error.to_string(),
        "no fabric versions available for Minecraft 1.20.1"
    );
}
