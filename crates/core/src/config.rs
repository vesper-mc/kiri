use std::{fs, io, path::PathBuf};

use kiri_auth::account::{DEFAULT_PLAYER_NAME, is_valid_player_name};
use serde::{Deserialize, Serialize};

use crate::{
    error::{Error, Result},
    paths::Paths,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_username: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_memory_mib: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<PathBuf>,
}

impl Config {
    pub fn load(paths: &Paths) -> Result<Self> {
        let file = paths.config_file();
        let contents = match fs::read(&file) {
            Ok(contents) => contents,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => return Err(Error::io(file, source)),
        };
        let config: Self = serde_json::from_slice(&contents)?;
        if let Some(name) = &config.default_username
            && !is_valid_player_name(name)
        {
            return Err(kiri_auth::Error::InvalidAccountName {
                name: name.to_owned(),
            }
            .into());
        }

        Ok(config)
    }

    pub fn offline_username(&self) -> &str {
        self.default_username
            .as_deref()
            .unwrap_or(DEFAULT_PLAYER_NAME)
    }
}
