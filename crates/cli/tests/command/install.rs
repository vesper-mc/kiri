use crate::common::*;
use kiri_cli::{
    app,
    command::install::{StatusOutput, require_version},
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
async fn install_of_an_unknown_version_suggests_similar_ones() {
    let context = context_for("cli-install-unknown");

    let error = app::run(&context, StatusOutput::Stdout, async |app| {
        app.install_version("9.9", Side::Client).await
    })
    .await
    .unwrap_err();

    assert!(error.to_string().starts_with("version not found: 9.9"));
    assert!(error.to_string().contains("latest release 1.0"));
}
