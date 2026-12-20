mod common;

use std::fs;

use common::{Server, fresh_dir};
use kiri_auth::{
    Error,
    account::{Account, Credentials, MicrosoftCredentials},
    microsoft::{Endpoints, MicrosoftAuth},
    registry::AccountRegistry,
    secret::Secret,
};
use kiri_registry::{PersistedRegistry, nameable::Nameable};

fn secret() -> Secret {
    Secret::new(b"test machine")
}

fn file(test: &str) -> std::path::PathBuf {
    fresh_dir(test).join(".accounts")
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

fn names(registry: &AccountRegistry) -> Vec<&str> {
    registry.entries().iter().map(Nameable::name).collect()
}

fn reload(file: &std::path::Path) -> AccountRegistry {
    AccountRegistry::load_from(file.to_path_buf(), secret()).unwrap()
}

#[test]
fn a_missing_file_is_an_empty_registry() {
    let registry = AccountRegistry::load_from(file("accounts-missing"), secret()).unwrap();

    assert!(names(&registry).is_empty());
}

#[test]
fn accounts_survive_a_reload_with_all_their_credentials() {
    let file = file("accounts-reload");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(Account::offline("Steve").unwrap()).unwrap();
    registry.add(microsoft("Alex", 5_000)).unwrap();

    let reloaded = reload(&file);

    assert_eq!(names(&reloaded), ["Alex", "Steve"]);
    assert_eq!(
        reloaded.entries().get("alex"),
        Some(&microsoft("Alex", 5_000))
    );
    assert_eq!(
        reloaded.entries().get("Steve"),
        Some(&Account::offline("Steve").unwrap())
    );
}

#[test]
fn the_file_is_binary_and_shows_neither_names_nor_tokens() {
    let file = file("accounts-binary");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(microsoft("AlexTheAccount", 5_000)).unwrap();

    let stored = fs::read(&file).unwrap();

    assert!(stored.starts_with(b"KIRI"));
    [
        &b"AlexTheAccount"[..],
        b"refresh-token-value",
        b"access-token-value",
        b"my-client",
    ]
    .iter()
    .for_each(|text| {
        assert!(
            !stored.windows(text.len()).any(|window| window == *text),
            "the file shows {:?}",
            String::from_utf8_lossy(text)
        );
    });
}

#[cfg(unix)]
#[test]
fn the_file_is_readable_by_its_owner_only() {
    use std::os::unix::fs::PermissionsExt;

    let file = file("accounts-permissions");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(Account::offline("Steve").unwrap()).unwrap();

    assert_eq!(
        fs::metadata(&file).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[test]
fn another_machine_cannot_open_the_file() {
    let file = file("accounts-other-machine");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(Account::offline("Steve").unwrap()).unwrap();

    let error = AccountRegistry::load_from(file.clone(), Secret::new(b"other"))
        .err()
        .unwrap();

    assert!(matches!(error, Error::AccountsUnreadable { path } if path == file));
}

#[test]
fn a_damaged_file_is_unreadable_and_left_untouched() {
    let file = file("accounts-damaged");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(Account::offline("Steve").unwrap()).unwrap();
    let mut stored = fs::read(&file).unwrap();
    let last = stored.len() - 1;
    stored[last] ^= 1;
    fs::write(&file, &stored).unwrap();

    let error = AccountRegistry::load_from(file.clone(), secret())
        .err()
        .unwrap();

    assert!(matches!(error, Error::AccountsUnreadable { .. }));
    assert_eq!(fs::read(&file).unwrap(), stored);
}

#[test]
fn text_in_place_of_the_file_is_unreadable() {
    let file = file("accounts-json");
    fs::write(&file, r#"{"accounts": []}"#).unwrap();

    assert!(matches!(
        AccountRegistry::load_from(file, secret()).err().unwrap(),
        Error::AccountsUnreadable { .. }
    ));
}

#[test]
fn a_truncated_file_is_unreadable() {
    let file = file("accounts-truncated");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(Account::offline("Steve").unwrap()).unwrap();
    let stored = fs::read(&file).unwrap();
    fs::write(&file, &stored[..stored.len() / 2]).unwrap();

    assert!(AccountRegistry::load_from(file, secret()).is_err());
}

#[test]
fn adding_a_taken_name_fails_whatever_the_case_and_changes_nothing() {
    let file = file("accounts-duplicate");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(Account::offline("Steve").unwrap()).unwrap();

    let error = registry.add(microsoft("STEVE", 1)).unwrap_err();

    assert!(matches!(error, Error::AlreadyExists { what: "account", name } if name == "STEVE"));
    assert_eq!(
        reload(&file).entries().get("steve").unwrap().credentials,
        Credentials::Offline
    );
}

#[test]
fn remove_returns_the_account_and_forgets_it() {
    let file = file("accounts-remove");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(Account::offline("Steve").unwrap()).unwrap();
    registry.add(Account::offline("Alex").unwrap()).unwrap();

    let removed = registry.remove("steve").unwrap();

    assert_eq!(removed.name, "Steve");
    assert_eq!(names(&registry), ["Alex"]);
    assert_eq!(names(&reload(&file)), ["Alex"]);
}

#[test]
fn removing_an_unknown_account_is_not_found() {
    let mut registry =
        AccountRegistry::load_from(file("accounts-remove-missing"), secret()).unwrap();

    assert_eq!(
        registry.remove("ghost").unwrap_err().to_string(),
        "account not found: ghost"
    );
}

#[test]
fn clear_forgets_every_account_and_counts_them() {
    let file = file("accounts-clear");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    registry.add(Account::offline("Steve").unwrap()).unwrap();
    registry.add(microsoft("Alex", 1)).unwrap();

    assert_eq!(registry.clear().unwrap(), 2);

    assert!(names(&registry).is_empty());
    assert!(names(&reload(&file)).is_empty());
}

#[test]
fn the_directory_of_the_file_is_created_when_missing() {
    let file = fresh_dir("accounts-new-directory")
        .join("not")
        .join("yet")
        .join(".accounts");
    let mut registry = AccountRegistry::load_from(file.clone(), secret()).unwrap();

    registry.add(Account::offline("Steve").unwrap()).unwrap();

    assert_eq!(names(&reload(&file)), ["Steve"]);
}

#[test]
fn a_failed_save_leaves_the_registry_as_it_was() {
    let directory = fresh_dir("accounts-unwritable");
    let file = directory.join("data").join(".accounts");
    let mut registry = AccountRegistry::load_from(file, secret()).unwrap();
    fs::write(directory.join("data"), "").unwrap();

    let error = registry
        .add(Account::offline("Steve").unwrap())
        .unwrap_err();

    assert!(matches!(error, Error::Io { .. }));
    assert!(names(&registry).is_empty());
}

struct Refreshing {
    server: Server,
    client: reqwest::Client,
    endpoints: Endpoints,
    file: std::path::PathBuf,
}

async fn refreshing(test: &str, profile_name: &'static str) -> Refreshing {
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
    Refreshing {
        endpoints: Endpoints::under(&server.url),
        server,
        client: reqwest::Client::new(),
        file: file(test),
    }
}

#[tokio::test]
async fn refreshing_stores_the_new_credentials() {
    let setup = refreshing("accounts-refresh", "Alex").await;
    let mut registry = AccountRegistry::load_from(setup.file.clone(), secret()).unwrap();
    registry.add(microsoft("Alex", 1)).unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let refreshed = registry.refresh(&auth, "alex").await.unwrap().clone();

    let Credentials::Microsoft(credentials) = &refreshed.credentials else {
        panic!("not a Microsoft account");
    };
    assert_eq!(credentials.access_token, "new-access");
    assert_eq!(credentials.refresh_token, "new-refresh");
    assert_eq!(reload(&setup.file).entries().get("Alex"), Some(&refreshed));
}

#[tokio::test]
async fn refreshing_follows_a_renamed_profile() {
    let setup = refreshing("accounts-refresh-renamed", "NewName").await;
    let mut registry = AccountRegistry::load_from(setup.file.clone(), secret()).unwrap();
    registry.add(microsoft("OldName", 1)).unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    registry.refresh(&auth, "OldName").await.unwrap();

    assert_eq!(names(&registry), ["NewName"]);
    assert_eq!(names(&reload(&setup.file)), ["NewName"]);
}

#[tokio::test]
async fn a_rename_onto_another_account_is_refused_and_changes_nothing() {
    let setup = refreshing("accounts-refresh-collision", "Taken").await;
    let mut registry = AccountRegistry::load_from(setup.file.clone(), secret()).unwrap();
    registry.add(microsoft("Mine", 1)).unwrap();
    registry.add(Account::offline("Taken").unwrap()).unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let error = registry.refresh(&auth, "Mine").await.err().unwrap();

    assert!(matches!(error, Error::AlreadyExists { .. }));
    assert_eq!(names(&registry), ["Mine", "Taken"]);
}

#[tokio::test]
async fn refreshing_an_unknown_account_is_not_found_without_a_request() {
    let setup = refreshing("accounts-refresh-missing", "Alex").await;
    let mut registry = AccountRegistry::load_from(setup.file.clone(), secret()).unwrap();
    let auth = MicrosoftAuth::new(&setup.client, &setup.endpoints);

    let error = registry.refresh(&auth, "ghost").await.err().unwrap();

    assert!(matches!(
        error,
        Error::NotFound {
            what: "account",
            ..
        }
    ));
    assert!(setup.server.requests().is_empty());
}

#[test]
fn concurrent_add_from_separate_registries_preserves_all_accounts() {
    let file = file("accounts-concurrent-add");
    let handles: Vec<_> = (0..4)
        .map(|index| {
            let file = file.clone();
            std::thread::spawn(move || {
                let mut registry = AccountRegistry::load_from(file, secret()).unwrap();
                registry
                    .add(Account::offline(&format!("Player{index}")).unwrap())
                    .unwrap();
            })
        })
        .collect();

    for handle in handles {
        handle.join().unwrap();
    }

    assert_eq!(
        names(&reload(&file)),
        ["Player0", "Player1", "Player2", "Player3"]
    );
}

#[tokio::test]
async fn refresh_reloads_and_preserves_an_account_added_concurrently() {
    let file = file("accounts-refresh-concurrent-add");
    let mut primary = AccountRegistry::load_from(file.clone(), secret()).unwrap();
    primary.add(microsoft("Alex", 1)).unwrap();
    let other_file = file.clone();
    let added = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let added_in_server = std::sync::Arc::clone(&added);
    let server = Server::serve(move |path| {
        if path == "/token" && !added_in_server.swap(true, std::sync::atomic::Ordering::SeqCst) {
            let mut secondary = AccountRegistry::load_from(other_file.clone(), secret()).unwrap();
            secondary.add(Account::offline("Steve").unwrap()).unwrap();
        }

        let body = match path {
            "/token" => {
                r#"{"access_token":"msa-access","refresh_token":"new-refresh","expires_in":3600}"#
                    .to_owned()
            }
            "/xbox" | "/xsts" => {
                r#"{"Token":"t","DisplayClaims":{"xui":[{"uhs":"h"}]}}"#.to_owned()
            }
            "/login" => r#"{"access_token":"new-access","expires_in":86400}"#.to_owned(),
            "/profile" => r#"{"id":"0123456789abcdef0123456789abcdef","name":"Alex"}"#.to_owned(),
            _ => return (404, Vec::new()),
        };
        (200, body.into_bytes())
    })
    .await;
    let client = reqwest::Client::new();
    let endpoints = Endpoints::under(&server.url);
    let auth = MicrosoftAuth::new(&client, &endpoints);

    primary.refresh(&auth, "Alex").await.unwrap();

    let reloaded = reload(&file);
    assert_eq!(names(&reloaded), ["Alex", "Steve"]);
    assert_eq!(names(&primary), ["Alex", "Steve"]);
    let Credentials::Microsoft(credentials) = &reloaded.entries().get("Alex").unwrap().credentials
    else {
        panic!("not a Microsoft account");
    };
    assert_eq!(credentials.refresh_token, "new-refresh");
}
