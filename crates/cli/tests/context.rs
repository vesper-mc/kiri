use kiri_cli::{command::install::StatusOutput, context::Context};
use kiri_core::paths::Paths;

#[test]
fn exposes_the_paths_it_was_built_with() {
    let context = Context::new(Paths::new("/data/kiri"));

    assert_eq!(context.paths(), &Paths::new("/data/kiri"));
}

#[test]
fn builds_the_http_client_once_and_shares_it() {
    let context = Context::new(Paths::new("/data/kiri"));

    let first = context.client().unwrap();
    let second = context.client().unwrap();

    assert!(std::ptr::eq(first, second));
}

#[test]
fn exposes_the_config_it_was_built_with() {
    let config = kiri_core::config::Config {
        default_username: Some("Alex".to_owned()),
        default_memory_mib: Some(4096),
        data_dir: None,
    };
    let context = Context::new(Paths::new("/data/kiri")).with_config(config.clone());

    assert_eq!(context.config(), &config);
}

#[test]
fn tracks_json_mode_and_clones_for_json_preserving_client() {
    let context = Context::new(Paths::new("/data/kiri"));
    assert!(!context.is_json());
    assert_eq!(context.status_output(), StatusOutput::Stdout);

    let json_context = context.with_json(true);
    assert!(json_context.is_json());
    assert_eq!(json_context.status_output(), StatusOutput::Stderr);

    let client = json_context.client().unwrap() as *const _;
    let plain = json_context.for_json(false);
    assert!(!plain.is_json());
    assert_eq!(plain.status_output(), StatusOutput::Stdout);
    assert!(json_context.is_json());
    assert_eq!(plain.paths(), json_context.paths());
    // Client is cloned into the new OnceCell so it stays initialized.
    assert!(!std::ptr::eq(client, plain.client().unwrap()));
}
