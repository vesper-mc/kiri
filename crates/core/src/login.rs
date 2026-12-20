use std::{fs, io, path::PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    account::{Account, Credentials, DEFAULT_PLAYER_NAME, Session},
    account_registry::AccountRegistry,
    error::{Error, Result},
    file,
    microsoft::MicrosoftAuth,
    paths::Paths,
    registry::PersistedRegistry,
    time,
};

const WHAT: &str = "account";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredLogin {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
}

/// Tracks the account used to launch instances, stored separately from the account registry.
pub struct LoginManager {
    file: PathBuf,
    account: Option<String>,
}

impl LoginManager {
    pub fn load(paths: &Paths) -> Result<Self> {
        Self::load_from(paths.login_file())
    }

    /// A missing file means no account is logged in (offline mode).
    pub fn load_from(file: PathBuf) -> Result<Self> {
        let account = match fs::read(&file) {
            Ok(contents) => serde_json::from_slice::<StoredLogin>(&contents)?.account,
            Err(source) if source.kind() == io::ErrorKind::NotFound => None,
            Err(source) => return Err(Error::io(file, source)),
        };

        Ok(Self { file, account })
    }

    pub fn current_name(&self) -> Option<&str> {
        self.account.as_deref()
    }

    pub fn current<'a>(&self, accounts: &'a AccountRegistry) -> Result<Option<&'a Account>> {
        let Some(name) = self.account.as_deref() else {
            return Ok(None);
        };

        accounts
            .entries()
            .get(name)
            .map(Some)
            .ok_or_else(|| not_found(name))
    }

    pub fn login<'a>(&mut self, accounts: &'a AccountRegistry, name: &str) -> Result<&'a Account> {
        let account = accounts
            .entries()
            .get(name)
            .ok_or_else(|| not_found(name))?;
        self.save(Some(&account.name))?;
        self.account = Some(account.name.clone());
        Ok(account)
    }

    pub fn logout(&mut self) -> Result<()> {
        match fs::remove_file(&self.file) {
            Ok(()) => {}
            Err(source) if source.kind() == io::ErrorKind::NotFound => {}
            Err(source) => return Err(Error::io(&self.file, source)),
        }

        self.account = None;
        Ok(())
    }

    /// Returns the active session, refreshing a stale Microsoft token and updating a renamed login.
    pub async fn session(
        &mut self,
        accounts: &mut AccountRegistry,
        auth: &MicrosoftAuth<'_>,
    ) -> Result<Session> {
        let Some(name) = self.account.clone() else {
            return Ok(Account::offline(DEFAULT_PLAYER_NAME)?.session());
        };

        let account = accounts
            .entries()
            .get(&name)
            .ok_or_else(|| not_found(&name))?;
        let stale = matches!(
            &account.credentials,
            Credentials::Microsoft(microsoft)
                if !microsoft.has_fresh_access_token(time::unix_seconds())
        );
        if !stale {
            return Ok(account.session());
        }

        let refreshed = accounts.refresh(auth, &name).await?;
        let refreshed_name = refreshed.name.clone();
        let session = refreshed.session();
        if refreshed_name != name {
            self.save(Some(&refreshed_name))?;
            self.account = Some(refreshed_name);
        }

        Ok(session)
    }

    fn save(&self, account: Option<&str>) -> Result<()> {
        if let Some(directory) = self.file.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(directory).map_err(|source| Error::io(directory, source))?;
        }

        let stored = StoredLogin {
            account: account.map(str::to_owned),
        };
        file::write(&self.file, serde_json::to_vec_pretty(&stored)?)
            .map_err(|source| Error::io(&self.file, source))
    }
}

fn not_found(name: &str) -> Error {
    Error::NotFound {
        what: WHAT,
        name: name.to_owned(),
    }
}
