use std::io;

use anyhow::{Context, anyhow};
use kiri_cli::ui::error_message::describe;
use kiri_core::Error;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[test]
fn java_not_found_suggests_how_to_configure_java() {
    let error: anyhow::Error = Error::JavaNotFound.into();

    assert_eq!(
        describe(&error),
        "no working Java found\ninstall Java, set JAVA_HOME, or set a path with `instance edit <name> java <path>`"
    );
}

#[test]
fn runtime_unavailable_explains_platform_and_fallback() {
    let error: anyhow::Error = Error::RuntimeUnavailable {
        component: "java-runtime-gamma".to_owned(),
        os: "linux",
        arch: "arm64",
    }
    .into();

    assert_eq!(
        describe(&error),
        "no Mojang Java runtime (java-runtime-gamma) for linux arm64\ninstall a matching system Java or set one with `instance edit <name> java <path>`"
    );
}

#[test]
fn hash_mismatch_suggests_retrying() {
    let error: anyhow::Error = Error::from(kiri_net::Error::HashMismatch {
        path: "/tmp/client.jar".into(),
    })
    .into();

    assert_eq!(
        describe(&error),
        "downloaded file is corrupted: /tmp/client.jar\ntry running the command again"
    );
}

#[test]
fn io_errors_are_described_by_kind() {
    let permission: anyhow::Error = Error::io(
        "/root/secret",
        io::Error::from(io::ErrorKind::PermissionDenied),
    )
    .into();
    let missing: anyhow::Error =
        Error::io("/tmp/missing", io::Error::from(io::ErrorKind::NotFound)).into();
    let full: anyhow::Error =
        Error::io("/tmp/full", io::Error::from(io::ErrorKind::StorageFull)).into();
    let other: anyhow::Error = Error::io("/tmp/other", io::Error::other("boom")).into();

    assert_eq!(
        describe(&permission),
        "permission denied: /root/secret\ncheck the file permissions for this path"
    );
    assert_eq!(
        describe(&missing),
        "file or directory not found: /tmp/missing"
    );
    assert_eq!(
        describe(&full),
        "not enough disk space while writing /tmp/full\nfree up some disk space and try again"
    );
    assert_eq!(describe(&other), "disk error at /tmp/other: boom");
}

#[tokio::test]
async fn http_status_error_reports_status_and_url() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/missing", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let read = socket.read(&mut buffer).await.unwrap_or(0);
            if read == 0 {
                break;
            }

            request.extend_from_slice(&buffer[..read]);
        }

        let _ = socket
            .write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n")
            .await;
        let _ = socket.shutdown().await;
    });
    let source = kiri_net::http::client()
        .unwrap()
        .get(&url)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap_err();
    let error: anyhow::Error = Error::from(kiri_net::Error::http(&url, source)).into();

    assert_eq!(
        describe(&error),
        format!(
            "server returned 404 Not Found for {url}\nthe remote service may be down or the requested file may be missing"
        )
    );
}

#[tokio::test]
async fn http_connect_error_reports_unreachable_url() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    drop(listener);
    let url = format!("http://{addr}/closed");
    let source = kiri_net::http::client()
        .unwrap()
        .get(&url)
        .send()
        .await
        .unwrap_err();
    let error: anyhow::Error = Error::from(kiri_net::Error::http(&url, source)).into();

    assert_eq!(
        describe(&error),
        format!(
            "could not reach {url}: connection failed\ncheck your internet connection and try again"
        )
    );
}

#[test]
fn cannot_start_missing_java_adds_edit_hint() {
    let error: anyhow::Error = Error::CannotStart {
        executable: "/no/such/java".into(),
        source: io::ErrorKind::NotFound.into(),
    }
    .into();

    assert!(describe(&error).starts_with("cannot start /no/such/java: "));
    assert!(
        describe(&error).ends_with("check the Java path with `instance edit <name> java <path>`")
    );
}

#[test]
fn a_missing_editor_does_not_blame_java() {
    let error = Err::<(), _>(io::Error::from(io::ErrorKind::NotFound))
        .context("cannot start the editor nope; set EDITOR to another one")
        .unwrap_err();

    assert!(!describe(&error).contains("Java"));
}

#[test]
fn vanilla_instance_mod_error_suggests_setting_a_loader() {
    let error: anyhow::Error = kiri_mods::Error::VanillaInstance {
        instance: "main".to_owned(),
    }
    .into();

    assert_eq!(
        describe(&error),
        "instance main is vanilla and has no mod loader\nset one with `instance edit main loader <fabric|forge|quilt|neoforge>`"
    );
}

#[test]
fn unrelated_errors_pass_through_unchanged() {
    let not_found: anyhow::Error = Error::NotFound {
        what: "instance",
        name: "ghost".to_owned(),
    }
    .into();
    let plain = anyhow!("something else");

    assert_eq!(describe(&not_found), "instance not found: ghost");
    assert_eq!(describe(&plain), "something else");
}

#[test]
fn offline_errors_suggest_launching_without_offline() {
    let version: anyhow::Error = Error::NotInstalled {
        what: "version",
        name: "1.20.1".to_owned(),
    }
    .into();
    let missing_file: anyhow::Error = Error::from(kiri_net::Error::MissingFile {
        path: "/tmp/client.jar".into(),
    })
    .into();
    let loader: anyhow::Error = Error::from(kiri_loader::Error::NotInstalled {
        loader: "fabric",
        game_version: "1.20.1".to_owned(),
        loader_version: "0.16.9".to_owned(),
    })
    .into();

    assert_eq!(
        describe(&version),
        "version is not installed locally: 1.20.1\nlaunch once without --offline to download it"
    );
    assert_eq!(
        describe(&missing_file),
        "required file is missing: /tmp/client.jar\nlaunch once without --offline to download it"
    );
    assert_eq!(
        describe(&loader),
        "fabric 0.16.9 for Minecraft 1.20.1 is not installed locally\nlaunch once without --offline to download it"
    );
}
