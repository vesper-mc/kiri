use std::io;

use kiri_net::Error;

#[test]
fn io_keeps_the_path_and_source() {
    let error = Error::io("a/b", io::Error::from(io::ErrorKind::NotFound));
    assert!(error.to_string().contains("a/b"));
}

#[test]
fn hash_mismatch_names_the_path() {
    let error = Error::HashMismatch {
        path: "client.jar".into(),
    };
    assert!(error.to_string().contains("client.jar"));
}
