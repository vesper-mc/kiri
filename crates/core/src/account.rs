use std::fmt;

use md5::{Digest, Md5};

use crate::{
    error::{Error, Result},
    nameable::Nameable,
};

const MAX_PLAYER_NAME_LENGTH: usize = 16;
const ACCESS_TOKEN_MARGIN_SECONDS: u64 = 60;
const OFFLINE_ACCESS_TOKEN: &str = "0";
const OFFLINE_USER_TYPE: &str = "legacy";
const MICROSOFT_USER_TYPE: &str = "msa";
pub const DEFAULT_PLAYER_NAME: &str = "Player";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Account {
    pub name: String,
    pub uuid: String,
    pub credentials: Credentials,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Credentials {
    Offline,
    Microsoft(MicrosoftCredentials),
}

#[derive(Clone, PartialEq, Eq)]
pub struct MicrosoftCredentials {
    pub client_id: String,
    pub refresh_token: String,
    pub access_token: String,
    pub access_token_expires_at: u64,
}

/// What the game needs to know about the player.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub name: String,
    pub uuid: String,
    pub access_token: String,
    pub user_type: &'static str,
}

impl fmt::Debug for MicrosoftCredentials {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("MicrosoftCredentials")
            .field("client_id", &self.client_id)
            .field("access_token_expires_at", &self.access_token_expires_at)
            .finish_non_exhaustive()
    }
}

impl MicrosoftCredentials {
    pub fn has_fresh_access_token(&self, now_seconds: u64) -> bool {
        now_seconds + ACCESS_TOKEN_MARGIN_SECONDS < self.access_token_expires_at
    }
}

impl Account {
    pub fn offline(name: &str) -> Result<Self> {
        if !is_valid_player_name(name) {
            return Err(Error::InvalidAccountName {
                name: name.to_owned(),
            });
        }

        Ok(Self {
            name: name.to_owned(),
            uuid: offline_uuid(name),
            credentials: Credentials::Offline,
        })
    }

    /// A Microsoft account hands out the access token it holds; refresh it first when it is stale.
    pub fn session(&self) -> Session {
        let (access_token, user_type) = match &self.credentials {
            Credentials::Offline => (OFFLINE_ACCESS_TOKEN.to_owned(), OFFLINE_USER_TYPE),
            Credentials::Microsoft(microsoft) => {
                (microsoft.access_token.clone(), MICROSOFT_USER_TYPE)
            }
        };
        Session {
            name: self.name.clone(),
            uuid: self.uuid.clone(),
            access_token,
            user_type,
        }
    }
}

impl Nameable for Account {
    fn name(&self) -> &str {
        &self.name
    }
}

/// Letters, digits and `_`, 1 to 16 characters, like Minecraft's own rule.
pub fn is_valid_player_name(name: &str) -> bool {
    (1..=MAX_PLAYER_NAME_LENGTH).contains(&name.len())
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// The 32 hex digits without dashes that Java's `UUID.nameUUIDFromBytes("OfflinePlayer:<name>")` gives.
pub fn offline_uuid(username: &str) -> String {
    let mut bytes: [u8; 16] = Md5::digest(format!("OfflinePlayer:{username}")).into();
    bytes[6] = bytes[6] & 0x0f | 0x30;
    bytes[8] = bytes[8] & 0x3f | 0x80;
    hex::encode(bytes)
}
