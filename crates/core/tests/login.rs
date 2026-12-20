mod common;

use std::{fs, path::PathBuf};

use common::{Server, fresh_dir};
use kiri_core::{
    Error,
    account::{Account, Credentials, DEFAULT_PLAYER_NAME, MicrosoftCredentials},
    account_registry::AccountRegistry,
    http,
    login::LoginManager,
    microsoft::{Endpoints, MicrosoftAuth},
    registry::PersistedRegistry,
    secret::Secret,
    time,
};

fn secret() -> Secret {
    Secret::new(b"test machine")
}

fn accounts_in(dir: &std::path::Path) -> AccountRegistry {
    AccountRegistry::load_from(dir.join(".accounts"), secret()).unwrap()
}

fn microsoft(name: &str, access_token_expires_at: u64) -> Account {
    Account {
        name: name.to_owned(),
        uuid: "0123456789abcdef0123456789abcdef".to_owned(),
        credentials: Credentials::Microsoft(MicrosoftCredentials {
            client_id: "my-client".to_owned(),
            refresh_token: "refresh-token-value".to_owned(),
            access_token: "access-token-value".to_owned(),
            access_token_expires_at,
        }),
    }
}

struct Setup {
    server: Server,
    client: reqwest::Client,
    endpoints: Endpoints,
    dir: PathBuf,
}

async fn setup(test: &str, profile_name: &'static str) -> Setup {
    let server = Server::serve(move |path| {
        let body = match path {
            "/token" => {
                r#"{"access_token":"msa-access","refresh_token":"new-refresh","expires_in":3600}"#
                    .to_owned()
            }
            "/xbox" | "/xsts" => {
                r#"{"Token":"t","DisplayClaims":{"xui":[{"uhs":"h"}]}}"#.to_owned()
            }
            "/login" => r#"{"access_token":"new-access","expires_in":86400}"#.to_owned(),
            "/profile" => {
                format!(r#"{{"id":"0123456789abcdef0123456789abcdef","name":"{profile_name}"}}"#)
            }
            _ => return (404, Vec::new()),
        };
        (200, body.into_bytes())
    })
    .await;
    Setup {
        endpoints: Endpoints::under(&server.url),
        server,
        client: http::client().unwrap(),
        dir: fresh_dir(test),
    }
}

#[test]
fn a_missing_file_means_no_login() {
    let dir = fresh_dir("login-missing");
    let accounts = accounts_in(&dir);
    let manager = LoginManager::load_from(dir.join("login.json")).unwrap();

    assert_eq!(manager.current_name(), None);
    assert_eq!(manager.current(&accounts).unwrap(), None);
}

#[test]
fn a_corrupt_file_fails_to_load() {
    let dir = fresh_dir("login-corrupt");
    let file = dir.join("login.json");
    fs::write(&file, "{ nope").unwrap();

    assert!(matches!(LoginManager::load_from(file), Err(Error::Json(_))));
}

#[test]
fn login_persists_the_canonical_account_name_and_survives_reload() {
    let dir = fresh_dir("login-persist");
    let mut accounts = accounts_in(&dir);
    accounts.add(Account::offline("Steve").unwrap()).unwrap();
    let file = dir.join("nested").join("login.json");
    let mut manager = LoginManager::load_from(file.clone()).unwrap();

    let logged_in = manager.login(&accounts, "steve").unwrap();

    assert_eq!(logged_in.name, "Steve");
    assert_eq!(manager.current_name(), Some("Steve"));
    let json: serde_json::Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(json, serde_json::json!({ "account": "Steve" }));
    let reloaded = LoginManager::load_from(file).unwrap();
    assert_eq!(reloaded.current_name(), Some("Steve"));
    assert_eq!(reloaded.current(&accounts).unwrap(), Some(logged_in));
}

#[test]
fn login_can_switch_between_accounts() {
    let dir = fresh_dir("login-switch");
    let mut accounts = accounts_in(&dir);
    accounts.add(Account::offline("Steve").unwrap()).unwrap();
    accounts.add(Account::offline("Alex").unwrap()).unwrap();
    let file = dir.join("login.json");
    let mut manager = LoginManager::load_from(file.clone()).unwrap();

    manager.login(&accounts, "Steve").unwrap();
    manager.login(&accounts, "alex").unwrap();

    assert_eq!(manager.current_name(), Some("Alex"));
    assert_eq!(
        LoginManager::load_from(file).unwrap().current_name(),
        Some("Alex")
    );
}

#[test]
fn login_with_an_unknown_account_keeps_the_previous_login() {
    let dir = fresh_dir("login-unknown");
    let mut accounts = accounts_in(&dir);
    accounts.add(Account::offline("Steve").unwrap()).unwrap();
    let file = dir.join("login.json");
    let mut manager = LoginManager::load_from(file.clone()).unwrap();
    manager.login(&accounts, "Steve").unwrap();

    let error = manager.login(&accounts, "ghost").unwrap_err();

    assert!(matches!(error, Error::NotFound { what: "account", name } if name == "ghost"));
    assert_eq!(manager.current_name(), Some("Steve"));
    assert_eq!(
        LoginManager::load_from(file).unwrap().current_name(),
        Some("Steve")
    );
}

#[test]
fn logout_removes_the_file_and_is_a_noop_when_already_logged_out() {
    let dir = fresh_dir("login-logout");
    let mut accounts = accounts_in(&dir);
    accounts.add(Account::offline("Steve").unwrap()).unwrap();
    let file = dir.join("login.json");
    let mut manager = LoginManager::load_from(file.clone()).unwrap();
    manager.login(&accounts, "Steve").unwrap();

    manager.logout().unwrap();

    assert_eq!(manager.current_name(), None);
    assert!(!file.exists());
    manager.logout().unwrap();
}

#[test]
fn a_failed_save_leaves_the_login_unchanged() {
    let dir = fresh_dir("login-unwritable");
    let mut accounts = accounts_in(&dir);
    accounts.add(Account::offline("Steve").unwrap()).unwrap();
    let file = dir.join("data").join("login.json");
    let mut manager = LoginManager::load_from(file).unwrap();
    fs::write(dir.join("data"), "").unwrap();

    let error = manager.login(&accounts, "Steve").unwrap_err();

    assert!(matches!(error, Error::Io { .. }));
    assert_eq!(manager.current_name(), None);
}

#[test]
fn current_reports_not_found_when_the_saved_account_was_removed() {
    let dir = fresh_dir("login-removed");
    let mut accounts = accounts_in(&dir);
    accounts.add(Account::offline("Steve").unwrap()).unwrap();
    let mut manager = LoginManager::load_from(dir.join("login.json")).unwrap();
    manager.login(&accounts, "Steve").unwrap();
    accounts.remove("Steve").unwrap();

    let error = manager.current(&accounts).unwrap_err();

    assert!(matches!(error, Error::NotFound { what: "account", name } if name == "Steve"));
}

#[tokio::test]
async fn session_without_a_login_returns_the_default_offline_player() {
    let setup = setup("login-session-default", "Alex").await;
    let mut accounts = accounts_in(&setup.dir);
    let mut manager = LoginManager::load_from(setup.dir.join("login.json")).unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let session = manager.session(&mut accounts, &auth).await.unwrap();

    assert_eq!(session.name, DEFAULT_PLAYER_NAME);
    assert_eq!(session.user_type, "legacy");
    assert!(setup.server.requests().is_empty());
}

#[tokio::test]
async fn an_offline_session_needs_no_request() {
    let setup = setup("login-session-offline", "Alex").await;
    let mut accounts = accounts_in(&setup.dir);
    accounts.add(Account::offline("Steve").unwrap()).unwrap();
    let mut manager = LoginManager::load_from(setup.dir.join("login.json")).unwrap();
    manager.login(&accounts, "Steve").unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let session = manager.session(&mut accounts, &auth).await.unwrap();

    assert_eq!(session.name, "Steve");
    assert_eq!(session.user_type, "legacy");
    assert!(setup.server.requests().is_empty());
}

#[tokio::test]
async fn a_fresh_microsoft_session_needs_no_request() {
    let setup = setup("login-session-fresh", "Alex").await;
    let mut accounts = accounts_in(&setup.dir);
    accounts
        .add(microsoft("Alex", time::unix_seconds() + 3_600))
        .unwrap();
    let mut manager = LoginManager::load_from(setup.dir.join("login.json")).unwrap();
    manager.login(&accounts, "Alex").unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let session = manager.session(&mut accounts, &auth).await.unwrap();

    assert_eq!(session.access_token, "access-token-value");
    assert!(setup.server.requests().is_empty());
}

#[tokio::test]
async fn a_stale_microsoft_session_refreshes_and_saves() {
    let setup = setup("login-session-stale", "Alex").await;
    let mut accounts = accounts_in(&setup.dir);
    accounts
        .add(microsoft("Alex", time::unix_seconds() + 10))
        .unwrap();
    let mut manager = LoginManager::load_from(setup.dir.join("login.json")).unwrap();
    manager.login(&accounts, "Alex").unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let session = manager.session(&mut accounts, &auth).await.unwrap();

    assert_eq!(session.access_token, "new-access");
    assert_eq!(session.user_type, "msa");
    let reloaded = accounts_in(&setup.dir);
    let Credentials::Microsoft(stored) = &reloaded.entries().get("Alex").unwrap().credentials
    else {
        panic!("not a Microsoft account");
    };
    assert_eq!(stored.access_token, "new-access");
}

#[tokio::test]
async fn a_stale_microsoft_session_updates_a_renamed_login() {
    let setup = setup("login-session-renamed", "NewName").await;
    let mut accounts = accounts_in(&setup.dir);
    accounts
        .add(microsoft("OldName", time::unix_seconds() + 10))
        .unwrap();
    let file = setup.dir.join("login.json");
    let mut manager = LoginManager::load_from(file.clone()).unwrap();
    manager.login(&accounts, "OldName").unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let session = manager.session(&mut accounts, &auth).await.unwrap();

    assert_eq!(session.name, "NewName");
    assert_eq!(manager.current_name(), Some("NewName"));
    assert_eq!(
        LoginManager::load_from(file).unwrap().current_name(),
        Some("NewName")
    );
    assert!(accounts_in(&setup.dir).entries().get("NewName").is_some());
}

#[tokio::test]
async fn session_for_a_missing_account_returns_not_found_without_a_request() {
    let setup = setup("login-session-missing", "Alex").await;
    let mut accounts = accounts_in(&setup.dir);
    accounts.add(Account::offline("Steve").unwrap()).unwrap();
    let mut manager = LoginManager::load_from(setup.dir.join("login.json")).unwrap();
    manager.login(&accounts, "Steve").unwrap();
    accounts.remove("Steve").unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let error = manager.session(&mut accounts, &auth).await.unwrap_err();

    assert!(matches!(error, Error::NotFound { what: "account", name } if name == "Steve"));
    assert!(setup.server.requests().is_empty());
}
