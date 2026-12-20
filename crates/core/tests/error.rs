use std::io;

use kiri_core::Error;

#[test]
fn io_error_names_the_path() {
    let error = Error::io("/data/kiri/cache", io::Error::other("disk on fire"));

    assert!(matches!(&error, Error::Io { path, .. } if path.ends_with("cache")));
    assert_eq!(
        error.to_string(),
        "io error at /data/kiri/cache: disk on fire"
    );
}

#[test]
fn json_error_converts_with_question_mark() {
    fn parse() -> kiri_core::Result<u32> {
        Ok(serde_json::from_str("nope")?)
    }

    assert!(matches!(parse(), Err(Error::Json(_))));
}

#[test]
fn messages_carry_their_context() {
    assert_eq!(
        Error::HashMismatch {
            path: "/a/b.jar".into()
        }
        .to_string(),
        "hash mismatch for /a/b.jar"
    );
    assert_eq!(
        Error::NotFound {
            what: "instance",
            name: "main".into()
        }
        .to_string(),
        "instance not found: main"
    );
    assert_eq!(
        Error::AlreadyExists {
            what: "instance",
            name: "main".into()
        }
        .to_string(),
        "instance already exists: main"
    );
    assert_eq!(
        Error::InvalidAccountName { name: "a b".into() }.to_string(),
        "invalid account name: \"a b\" (use 1 to 16 letters, digits or `_`)"
    );
    assert_eq!(
        Error::AccountsUnreadable {
            path: "/data/.accounts".into()
        }
        .to_string(),
        "cannot open the accounts file /data/.accounts: it is damaged or was saved on another machine"
    );
    assert_eq!(
        Error::NotMicrosoftAccount {
            name: "Steve".into()
        }
        .to_string(),
        "Steve is an offline account and has nothing to refresh"
    );
    assert_eq!(
        Error::SignIn {
            step: "Xbox Live",
            detail: "nope".into()
        }
        .to_string(),
        "Microsoft sign-in failed at Xbox Live: nope"
    );
    assert!(
        Error::InvalidInstanceName {
            name: "../x".into()
        }
        .to_string()
        .starts_with("invalid instance name: \"../x\"")
    );
    assert_eq!(
        Error::JavaNotFound.to_string(),
        "no working Java found; install one or set JAVA_HOME"
    );
    assert_eq!(
        Error::InvalidRuntimePath {
            path: "../escaped".into()
        }
        .to_string(),
        "unsafe path in Java runtime manifest: ../escaped"
    );
    assert_eq!(
        Error::UnsafePath {
            path: "../lib.jar".into()
        }
        .to_string(),
        "unsafe path in metadata: ../lib.jar"
    );
    assert_eq!(
        Error::InvalidMavenCoordinate {
            coordinate: "bad".into()
        }
        .to_string(),
        "invalid Maven coordinate: bad"
    );
    assert_eq!(
        Error::LoaderUnavailable {
            loader: "fabric",
            game_version: "1.0".into()
        }
        .to_string(),
        "no fabric versions available for Minecraft 1.0"
    );
    assert_eq!(
        Error::ForgeInstaller {
            detail: "missing".into()
        }
        .to_string(),
        "invalid Forge installer: missing"
    );
    assert_eq!(
        Error::ForgeProcessor {
            processor: "tool".into(),
            detail: "boom".into()
        }
        .to_string(),
        "Forge processor tool failed: boom"
    );
    assert_eq!(
        Error::NoDataDir.to_string(),
        "could not determine the data directory"
    );
}

fn reqwest_error() -> reqwest::Error {
    reqwest::Client::new().get("not a url").build().unwrap_err()
}

#[test]
fn http_error_names_the_url() {
    let error = Error::http("https://example.invalid/a.json", reqwest_error());

    assert!(
        error
            .to_string()
            .starts_with("request to https://example.invalid/a.json failed: ")
    );
}

#[test]
fn http_client_error_has_its_own_message() {
    let error = Error::HttpClient(reqwest_error());

    assert!(
        error
            .to_string()
            .starts_with("cannot build the HTTP client: ")
    );
}
