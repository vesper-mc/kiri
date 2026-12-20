use std::{fs, io, path::PathBuf};

use kiri_fs::FileLock;
use kiri_registry::PersistedRegistry;
use serde::{Deserialize, Serialize};

use crate::{
    account::{Account, Credentials, DEFAULT_PLAYER_NAME, Session},
    error::{Error, Result},
    microsoft::MicrosoftAuth,
    registry::AccountRegistry,
    unix_seconds,
};

const WHAT: &str = "account";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoredLogin {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    account: Option<String>,
}

pub struct LoginManager {
    file: PathBuf,
    account: Option<String>,
}

impl LoginManager {
    pub fn load(file: PathBuf) -> Result<Self> {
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
        let _lock = self.lock()?;
        self.save(Some(&account.name))?;
        self.account = Some(account.name.clone());
        Ok(account)
    }

    pub fn logout(&mut self) -> Result<()> {
        let parent_exists = self
            .file
            .parent()
            .is_none_or(|dir| dir.as_os_str().is_empty() || dir.exists());
        if parent_exists {
            let _lock = self.lock()?;
            match fs::remove_file(&self.file) {
                Ok(()) => {
                    let _ = kiri_fs::sync_parent_dir(&self.file);
                }
                Err(source) if source.kind() == io::ErrorKind::NotFound => {}
                Err(source) => return Err(Error::io(&self.file, source)),
            }
        }

        self.account = None;
        Ok(())
    }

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
                if !microsoft.has_fresh_access_token(unix_seconds())
        );
        if !stale {
            return Ok(account.session());
        }

        let refreshed = accounts.refresh(auth, &name).await?;
        let refreshed_name = refreshed.name.clone();
        let session = refreshed.session();
        if refreshed_name != name {
            let _lock = self.lock()?;
            self.save(Some(&refreshed_name))?;
            self.account = Some(refreshed_name);
        }

        Ok(session)
    }

    fn lock(&self) -> Result<FileLock> {
        if let Some(directory) = self.file.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(directory).map_err(|source| Error::io(directory, source))?;
        }

        let lock_path = kiri_fs::with_suffix(&self.file, ".lock");
        FileLock::exclusive(&lock_path).map_err(|source| Error::io(lock_path, source))
    }

    fn save(&self, account: Option<&str>) -> Result<()> {
        if let Some(directory) = self.file.parent().filter(|dir| !dir.as_os_str().is_empty()) {
            fs::create_dir_all(directory).map_err(|source| Error::io(directory, source))?;
        }

        let stored = StoredLogin {
            account: account.map(str::to_owned),
        };
        kiri_fs::write(&self.file, serde_json::to_vec_pretty(&stored)?)
            .map_err(|source| Error::io(&self.file, source))
    }
}

fn not_found(name: &str) -> Error {
    Error::NotFound {
        what: WHAT,
        name: name.to_owned(),
    }
}
