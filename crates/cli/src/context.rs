use std::cell::OnceCell;

use kiri_core::{config::Config, paths::Paths};
use kiri_net::http::{self, Client};

use crate::{command::install::StatusOutput, theme::SharedTheme};

pub struct Context {
    paths: Paths,
    client: OnceCell<Client>,
    theme: SharedTheme,
    config: Config,
    json: bool,
}

impl Context {
    pub fn new(paths: Paths) -> Self {
        Self::with_theme(paths, SharedTheme::default())
    }

    pub fn with_theme(paths: Paths, theme: SharedTheme) -> Self {
        Self {
            paths,
            client: OnceCell::new(),
            theme,
            config: Config::default(),
            json: false,
        }
    }

    pub fn with_config(self, config: Config) -> Self {
        Self { config, ..self }
    }

    pub fn with_json(self, json: bool) -> Self {
        Self { json, ..self }
    }

    pub fn for_json(&self, json: bool) -> Self {
        let client = OnceCell::new();
        if let Some(existing) = self.client.get() {
            let _ = client.set(existing.clone());
        }

        Self {
            paths: self.paths.clone(),
            client,
            theme: self.theme.clone(),
            config: self.config.clone(),
            json,
        }
    }

    pub fn is_json(&self) -> bool {
        self.json
    }

    pub fn status_output(&self) -> StatusOutput {
        if self.json {
            StatusOutput::Stderr
        } else {
            StatusOutput::Stdout
        }
    }

    pub fn paths(&self) -> &Paths {
        &self.paths
    }

    pub fn theme(&self) -> &SharedTheme {
        &self.theme
    }

    pub fn config(&self) -> &Config {
        &self.config
    }

    pub fn client(&self) -> kiri_core::Result<&Client> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }

        let client = http::client()?;
        Ok(self.client.get_or_init(|| client))
    }
}
