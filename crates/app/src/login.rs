use kiri_auth::{
    account::{Account, Session},
    login::LoginManager,
    microsoft::{Endpoints, MicrosoftAuth},
    registry::AccountRegistry,
};
use kiri_core::paths::Paths;
use kiri_net::http::Client;

use crate::error::Result;

pub fn current_account(paths: &Paths, offline_username: &str) -> Result<Account> {
    let manager = LoginManager::load(paths.login_file())?;
    let accounts = AccountRegistry::load(paths.accounts_file())?;
    match manager.current(&accounts)? {
        Some(account) => Ok(account.clone()),
        None => Ok(Account::offline(offline_username)?),
    }
}

pub fn offline_session(paths: &Paths, offline_username: &str) -> Result<Session> {
    let account = current_account(paths, offline_username)?;
    Ok(Account::offline(&account.name)?.session())
}

/// Plays offline under the name of the account when the sign-in servers cannot be reached.
pub async fn session(client: &Client, paths: &Paths, offline_username: &str) -> Result<Session> {
    let mut manager = LoginManager::load(paths.login_file())?;
    let Some(name) = manager.current_name().map(str::to_owned) else {
        return Ok(Account::offline(offline_username)?.session());
    };

    let mut accounts = AccountRegistry::load(paths.accounts_file())?;
    let endpoints = Endpoints::production();
    let auth = MicrosoftAuth::new(client, &endpoints);
    match manager.session(&mut accounts, &auth).await {
        Err(error @ kiri_auth::Error::Http { .. }) => {
            tracing::warn!(%error, "could not refresh account {name}; playing offline");
            Ok(Account::offline(&name)?.session())
        }
        session => Ok(session?),
    }
}
