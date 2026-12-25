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
    assert!(
        Error::InvalidInstanceName {
            name: "a\nb".into()
        }
        .to_string()
        .starts_with("invalid instance name: \"a\\nb\"")
    );
    assert_eq!(
        Error::InstanceRunning {
            name: "main".into()
        }
        .to_string(),
        "instance main is running; close the game first"
    );
    assert_eq!(
        Error::InstanceBusy {
            name: "main".into()
        }
        .to_string(),
        "instance main is being changed by another command; try again when it is done"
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
        Error::NoDataDir.to_string(),
        "could not determine the data directory"
    );
    assert_eq!(
        Error::InvalidArchive {
            path: "/tmp/pack.zip".into(),
            reason: "missing instance.json".into(),
        }
        .to_string(),
        "invalid instance archive /tmp/pack.zip: missing instance.json"
    );
    assert_eq!(
        Error::InvalidBackupName {
            name: "../bad".into(),
        }
        .to_string(),
        "invalid backup name: \"../bad\" (it must work as a file name on every system)"
    );
}

#[test]
fn sub_crate_errors_convert_transparently() {
    let net_error = kiri_net::Error::HashMismatch {
        path: "/a/b.jar".into(),
    };
    assert_eq!(
        Error::from(net_error).to_string(),
        "hash mismatch for /a/b.jar"
    );

    let auth_error = kiri_auth::Error::NotMicrosoftAccount {
        name: "Steve".into(),
    };
    assert_eq!(
        Error::from(auth_error).to_string(),
        "Steve is an offline account and has nothing to refresh"
    );

    let loader_error = kiri_loader::Error::LoaderUnavailable {
        loader: "fabric",
        game_version: "1.0".into(),
    };
    assert_eq!(
        Error::from(loader_error).to_string(),
        "no fabric versions available for Minecraft 1.0"
    );
}
