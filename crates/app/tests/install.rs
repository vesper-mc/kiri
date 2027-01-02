mod common;

use std::fs;

use kiri_app::{App, Error, install::Platform, progress::Progress};
use kiri_core::{Error as CoreError, manifest::LoaderSpec};
use kiri_meta::{loader::LoaderKind, side::Side};
use kiri_net::http;
use tokio::sync::mpsc::unbounded_channel;

#[tokio::test]
async fn install_downloads_a_version_into_the_shared_store_and_reports_it() {
    let paths = common::paths_with_installable_versions("app-install-store").await;
    let client = http::client().unwrap();
    let (progress, mut received) = unbounded_channel();

    App::new(&client, &paths, &progress)
        .install_version("1.0", Side::Client)
        .await
        .unwrap();
    drop(progress);

    assert_eq!(
        fs::read_to_string(paths.root().join("versions/1.0/1.0.jar")).unwrap(),
        "client"
    );
    assert_eq!(received.recv().await, Some(Progress::DownloadsStarted));
    let mut last = None;
    while let Some(reported) = received.recv().await {
        last = Some(reported);
    }

    assert_eq!(
        last,
        Some(Progress::Installed {
            name: "1.0".to_owned()
        })
    );
}

#[tokio::test]
async fn install_is_idempotent() {
    let paths = common::paths_with_installable_versions("app-install-twice").await;
    let client = http::client().unwrap();
    let (progress, _received) = unbounded_channel();
    let app = App::new(&client, &paths, &progress);

    let first = app.install_version("1.0", Side::Client).await.unwrap();
    let second = app.install_version("1.0", Side::Client).await.unwrap();

    assert_eq!(first.id, second.id);
}

#[tokio::test]
async fn paper_cannot_be_installed_for_a_client() {
    let paths = common::paths_with_installable_versions("app-install-paper").await;
    let client = http::client().unwrap();
    let (progress, _received) = unbounded_channel();
    let app = App::new(&client, &paths, &progress);
    let game = app.install_version("1.0", Side::Client).await.unwrap();
    let platform = Platform {
        game: &game,
        side: Side::Client,
        java_path: None,
    };

    let error = app
        .install_loader(&LoaderSpec::unpinned(LoaderKind::Paper), platform)
        .await
        .unwrap_err();

    assert!(matches!(
        error,
        Error::Core(CoreError::ServerOnlyLoader { .. })
    ));
}
