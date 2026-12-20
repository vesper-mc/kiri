use std::io;

use kiri_auth::Error;

#[test]
fn io_keeps_the_path_and_source() {
    let error = Error::io("a/b", io::Error::from(io::ErrorKind::NotFound));
    assert!(error.to_string().contains("a/b"));
}

#[test]
fn sign_in_formats_step_and_detail() {
    let error = Error::SignIn {
        step: "token",
        detail: "expired".to_owned(),
    };
    assert_eq!(
        error.to_string(),
        "Microsoft sign-in failed at token: expired"
    );
}
