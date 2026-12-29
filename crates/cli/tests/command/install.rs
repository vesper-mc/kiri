use crate::common::*;
use kiri_cli::{
    command::action::LoaderChoice,
    command::install::{StatusOutput, install, install_loader, require_version},
    context::Context,
};
use kiri_core::paths::Paths;
use kiri_meta::side::Side;

fn context_for(test: &str) -> Context {
    let data_home = data_home_with_installable_version(test);
    Context::new(Paths::new(data_home.join("kiri")))
}

#[tokio::test]
async fn a_given_version_is_passed_through_without_going_online() {
    let context = Context::new(Paths::new("/nonexistent/kiri"));

    let version = require_version(&context, Some("1.0".to_owned()))
        .await
        .unwrap();

    assert_eq!(version, "1.0");
}

#[tokio::test]
async fn a_missing_version_is_an_error_listing_the_latest_ones() {
    let context = context_for("cli-install-require");

    let error = require_version(&context, None).await.unwrap_err();

    assert!(error.to_string().starts_with("no version given"));
    assert!(error.to_string().contains("recent releases:\n  1.0"));
}

#[tokio::test]
async fn install_downloads_a_version_into_the_shared_store() {
    let data_home = data_home_with_installable_version("cli-install-store");
    let context = Context::new(Paths::new(data_home.join("kiri")));

    install(&context, "1.0", Side::Client, StatusOutput::Stdout)
        .await
        .unwrap();

    assert_eq!(
        std::fs::read_to_string(data_home.join("kiri/versions/1.0/1.0.jar")).unwrap(),
        "client"
    );
}

#[tokio::test]
async fn install_is_idempotent() {
    let context = context_for("cli-install-twice");

    install(&context, "1.0", Side::Client, StatusOutput::Stdout)
        .await
        .unwrap();

    install(&context, "1.0", Side::Client, StatusOutput::Stdout)
        .await
        .unwrap();
}

#[tokio::test]
async fn install_of_an_unknown_version_suggests_similar_ones() {
    let context = context_for("cli-install-unknown");

    let error = install(&context, "9.9", Side::Client, StatusOutput::Stdout)
        .await
        .unwrap_err();

    assert!(error.to_string().starts_with("version not found: 9.9"));
    assert!(error.to_string().contains("latest release 1.0"));
}

#[tokio::test]
async fn a_forge_server_cannot_be_installed_yet() {
    let error = install_loader(
        &Context::new(Paths::new("/nonexistent/kiri")),
        "1.0",
        Side::Server,
        &LoaderChoice::Forge(None),
        None,
        None,
        StatusOutput::Stdout,
    )
    .await
    .unwrap_err();

    assert!(error.to_string().contains("cannot run forge servers yet"));
}
