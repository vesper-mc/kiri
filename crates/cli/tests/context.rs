use kiri_cli::context::Context;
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
