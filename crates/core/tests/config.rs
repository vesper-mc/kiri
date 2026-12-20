mod common;

use std::{fs, path::PathBuf};

use common::fresh_dir;
use kiri_auth::account::DEFAULT_PLAYER_NAME;
use kiri_core::{Error, config::Config, paths::Paths};

#[test]
fn missing_config_file_returns_defaults() {
    let dir = fresh_dir("config-missing");
    let paths = Paths::new(dir);

    let config = Config::load(&paths).unwrap();

    assert_eq!(config, Config::default());
    assert_eq!(config.offline_username(), DEFAULT_PLAYER_NAME);
}

#[test]
fn loads_all_fields_from_json() {
    let dir = fresh_dir("config-valid");
    let paths = Paths::new(dir);
    fs::write(
        paths.config_file(),
        r#"{"defaultUsername":"Steve","defaultMemoryMib":4096,"dataDir":"/tmp/custom-kiri"}"#,
    )
    .unwrap();

    let config = Config::load(&paths).unwrap();

    assert_eq!(config.default_username.as_deref(), Some("Steve"));
    assert_eq!(config.default_memory_mib, Some(4096));
    assert_eq!(config.data_dir, Some(PathBuf::from("/tmp/custom-kiri")));
    assert_eq!(config.offline_username(), "Steve");
}

#[test]
fn rejects_an_invalid_default_username() {
    let dir = fresh_dir("config-bad-username");
    let paths = Paths::new(dir);
    fs::write(paths.config_file(), r#"{"defaultUsername":"bad name!"}"#).unwrap();

    let error = Config::load(&paths).unwrap_err();

    assert!(matches!(
        error,
        Error::Auth(kiri_auth::Error::InvalidAccountName { .. })
    ));
}

#[test]
fn rejects_invalid_json() {
    let dir = fresh_dir("config-bad-json");
    let paths = Paths::new(dir);
    fs::write(paths.config_file(), "{not json").unwrap();

    let error = Config::load(&paths).unwrap_err();

    assert!(matches!(error, Error::Json(_)));
}
