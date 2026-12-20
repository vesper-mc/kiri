use std::{
    fs,
    path::{Path, PathBuf},
};

use kiri_fs::FileLock;
use kiri_registry::{PersistedRegistry, Registry};

use crate::{
    account::{Account, Credentials, MicrosoftCredentials},
    codec::{Reader, Writer},
    error::{Error, Result},
    microsoft::MicrosoftAuth,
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
    pub fn load(file: PathBuf) -> Result<Self> {
        Self::load_from(file, Secret::for_this_machine())
    }

    pub fn load_from(file: PathBuf, secret: Secret) -> Result<Self> {
        let entries = read_entries(&file, &secret)?;
        Ok(Self {
            file,
            secret,
            entries,
        })
    }

    pub async fn refresh(&mut self, auth: &MicrosoftAuth<'_>, name: &str) -> Result<&Account> {
        let current = self
            .entries
            .get(name)
            .ok_or_else(|| not_found(name))?
            .clone();
        let refreshed = auth.refresh(&current).await?;
        let refreshed_name = refreshed.name.clone();
        let _lock = self.lock()?;
        let mut disk = read_entries(&self.file, &self.secret)?;
        let current_name = disk
            .get(name)
            .map(|account| account.name.clone())
            .ok_or_else(|| not_found(name))?;
        let renamed_to_a_taken_name = !refreshed.name.eq_ignore_ascii_case(&current_name)
            && disk.get(&refreshed.name).is_some();
        if renamed_to_a_taken_name {
            return Err(already_exists(&refreshed.name));
        }

        disk.unregister(name).ok_or_else(|| not_found(name))?;
        let _ = disk.register(refreshed);
        save_entries(&self.file, &self.secret, &disk)?;
        self.entries = disk;
        self.entries
            .get(&refreshed_name)
            .ok_or_else(|| not_found(&refreshed_name))
    }

    fn lock(&self) -> Result<FileLock> {
        ensure_parent_dir(&self.file)?;
        let lock_path = kiri_fs::with_suffix(&self.file, ".lock");
        FileLock::exclusive(&lock_path).map_err(|source| Error::io(lock_path, source))
    }
}

impl PersistedRegistry for AccountRegistry {
    type Entry = Account;
    type Error = Error;

    fn entries(&self) -> &Registry<Account> {
        &self.entries
    }

    fn add(&mut self, account: Account) -> Result<()> {
        let _lock = self.lock()?;
        let mut disk = read_entries(&self.file, &self.secret)?;
        disk.register(account)
            .map_err(|taken| already_exists(&taken.name))?;
        save_entries(&self.file, &self.secret, &disk)?;
        self.entries = disk;
        Ok(())
    }

    fn remove(&mut self, name: &str) -> Result<Account> {
        let _lock = self.lock()?;
        let mut disk = read_entries(&self.file, &self.secret)?;
        let removed = disk.unregister(name).ok_or_else(|| not_found(name))?;
        save_entries(&self.file, &self.secret, &disk)?;
        self.entries = disk;
        Ok(removed)
    }

    fn clear(&mut self) -> Result<usize> {
        let _lock = self.lock()?;
        let mut disk = read_entries(&self.file, &self.secret)?;
        let count = disk.iter().count();
        disk.clear();
        save_entries(&self.file, &self.secret, &disk)?;
        self.entries = disk;
        Ok(count)
    }
}

fn read_entries(file: &Path, secret: &Secret) -> Result<Registry<Account>> {
    let accounts = match fs::read(file) {
        Ok(stored) => open(secret, &stored).ok_or_else(|| Error::AccountsUnreadable {
            path: file.to_path_buf(),
        })?,
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(source) => return Err(Error::io(file, source)),
    };

    let mut entries = Registry::default();
    for account in accounts {
        entries
            .register(account)
            .map_err(|_| Error::AccountsUnreadable {
                path: file.to_path_buf(),
            })?;
    }

    Ok(entries)
}

fn save_entries(file: &Path, secret: &Secret, entries: &Registry<Account>) -> Result<()> {
    let accounts: Vec<&Account> = entries.iter().collect();
    let sealed = secret.seal(&encode(&accounts), &HEADER);
    ensure_parent_dir(file)?;
    kiri_fs::write_private(file, [HEADER.as_slice(), &sealed].concat())
        .map_err(|source| Error::io(file, source))
}

fn ensure_parent_dir(file: &Path) -> Result<()> {
    if let Some(directory) = file.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        fs::create_dir_all(directory).map_err(|source| Error::io(directory, source))?;
    }

    Ok(())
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
