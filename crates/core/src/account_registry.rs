use std::{fs, path::PathBuf};

use crate::{
    account::{Account, Credentials, MicrosoftCredentials},
    codec::{Reader, Writer},
    error::{Error, Result},
    file,
    microsoft::MicrosoftAuth,
    paths::Paths,
    registry::{PersistedRegistry, Registry},
    secret::Secret,
};

const WHAT: &str = "account";
const HEADER: [u8; 5] = *b"KIRI\x01";
const OFFLINE: u8 = 0;
const MICROSOFT: u8 = 1;

/// One binary file: a plain header, then everything else sealed to this machine.
pub struct AccountRegistry {
    file: PathBuf,
    secret: Secret,
    entries: Registry<Account>,
}

impl AccountRegistry {
    pub fn load(paths: &Paths) -> Result<Self> {
        Self::load_from(paths.accounts_file(), Secret::for_this_machine())
    }

    /// A missing file is an empty registry.
    pub fn load_from(file: PathBuf, secret: Secret) -> Result<Self> {
        let accounts = match fs::read(&file) {
            Ok(stored) => open(&secret, &stored)
                .ok_or_else(|| Error::AccountsUnreadable { path: file.clone() })?,
            Err(source) if source.kind() == std::io::ErrorKind::NotFound => Vec::new(),
            Err(source) => return Err(Error::io(file, source)),
        };

        let mut entries = Registry::default();
        for account in accounts {
            entries
                .register(account)
                .map_err(|_| Error::AccountsUnreadable { path: file.clone() })?;
        }

        Ok(Self {
            file,
            secret,
            entries,
        })
    }

    /// Signs in again with the stored refresh token, which also picks up a renamed profile.
    pub async fn refresh(&mut self, auth: &MicrosoftAuth<'_>, name: &str) -> Result<&Account> {
        let current = self.entries.get(name).ok_or_else(|| not_found(name))?;
        let refreshed = auth.refresh(current).await?;
        let renamed_to_a_taken_name = !refreshed.name.eq_ignore_ascii_case(&current.name)
            && self.entries.get(&refreshed.name).is_some();
        if renamed_to_a_taken_name {
            return Err(already_exists(&refreshed.name));
        }

        let refreshed_name = refreshed.name.clone();
        let previous = self
            .entries
            .unregister(name)
            .ok_or_else(|| not_found(name))?;
        let _ = self.entries.register(refreshed);
        if let Err(error) = self.save() {
            self.entries.unregister(&refreshed_name);
            let _ = self.entries.register(previous);
            return Err(error);
        }

        self.entries
            .get(&refreshed_name)
            .ok_or_else(|| not_found(&refreshed_name))
    }

    fn save(&self) -> Result<()> {
        let accounts: Vec<&Account> = self.entries.iter().collect();
        let sealed = self.secret.seal(&encode(&accounts), &HEADER);
        if let Some(directory) = self.file.parent() {
            fs::create_dir_all(directory).map_err(|source| Error::io(directory, source))?;
        }

        file::write(&self.file, [HEADER.as_slice(), &sealed].concat())
            .map_err(|source| Error::io(&self.file, source))?;
        restrict_to_owner(&self.file)
    }
}

impl PersistedRegistry for AccountRegistry {
    type Entry = Account;

    fn entries(&self) -> &Registry<Account> {
        &self.entries
    }

    fn add(&mut self, account: Account) -> Result<()> {
        let name = account.name.clone();
        self.entries
            .register(account)
            .map_err(|taken| already_exists(&taken.name))?;
        self.save().inspect_err(|_| {
            self.entries.unregister(&name);
        })
    }

    fn remove(&mut self, name: &str) -> Result<Account> {
        let removed = self
            .entries
            .unregister(name)
            .ok_or_else(|| not_found(name))?;
        match self.save() {
            Ok(()) => Ok(removed),
            Err(error) => {
                let _ = self.entries.register(removed);
                Err(error)
            }
        }
    }

    fn clear(&mut self) -> Result<usize> {
        let previous: Vec<Account> = self.entries.iter().cloned().collect();
        self.entries.clear();
        if let Err(error) = self.save() {
            previous.into_iter().for_each(|account| {
                let _ = self.entries.register(account);
            });
            return Err(error);
        }

        Ok(previous.len())
    }
}

fn encode(accounts: &[&Account]) -> Vec<u8> {
    let mut writer = Writer::default();
    writer.u32(u32::try_from(accounts.len()).expect("fewer than 2^32 accounts"));
    for account in accounts {
        match &account.credentials {
            Credentials::Offline => {
                writer.u8(OFFLINE).text(&account.name).text(&account.uuid);
            }
            Credentials::Microsoft(microsoft) => {
                writer
                    .u8(MICROSOFT)
                    .text(&account.name)
                    .text(&account.uuid)
                    .text(&microsoft.client_id)
                    .text(&microsoft.refresh_token)
                    .text(&microsoft.access_token)
                    .u64(microsoft.access_token_expires_at);
            }
        }
    }

    writer.into_bytes()
}

fn open(secret: &Secret, stored: &[u8]) -> Option<Vec<Account>> {
    let sealed = stored.strip_prefix(&HEADER)?;
    let plain = secret.open(sealed, &HEADER)?;
    let mut reader = Reader::new(&plain);
    let count = reader.u32()?;
    let accounts = (0..count)
        .map(|_| read_account(&mut reader))
        .collect::<Option<Vec<_>>>()?;
    reader.is_empty().then_some(accounts)
}

fn read_account(reader: &mut Reader<'_>) -> Option<Account> {
    let kind = reader.u8()?;
    let name = reader.text()?;
    let uuid = reader.text()?;
    let credentials = match kind {
        OFFLINE => Credentials::Offline,
        MICROSOFT => Credentials::Microsoft(MicrosoftCredentials {
            client_id: reader.text()?,
            refresh_token: reader.text()?,
            access_token: reader.text()?,
            access_token_expires_at: reader.u64()?,
        }),
        _ => return None,
    };
    Some(Account {
        name,
        uuid,
        credentials,
    })
}

fn already_exists(name: &str) -> Error {
    Error::AlreadyExists {
        what: WHAT,
        name: name.to_owned(),
    }
}

fn not_found(name: &str) -> Error {
    Error::NotFound {
        what: WHAT,
        name: name.to_owned(),
    }
}

#[cfg(unix)]
fn restrict_to_owner(file: &std::path::Path) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    fs::set_permissions(file, fs::Permissions::from_mode(0o600))
        .map_err(|source| Error::io(file, source))
}

#[cfg(not(unix))]
fn restrict_to_owner(_file: &std::path::Path) -> Result<()> {
    Ok(())
}
