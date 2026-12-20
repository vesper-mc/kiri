use std::cell::OnceCell;

use kiri_core::{
    config::Config,
    http::{self, Client},
    paths::Paths,
};

use crate::theme::SharedTheme;

pub struct Context {
    paths: Paths,
    client: OnceCell<Client>,
    theme: SharedTheme,
    config: Config,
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
        }
    }

    pub fn with_config(self, config: Config) -> Self {
        Self { config, ..self }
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

    /// Built on first use and then shared, so commands that never go online do not pay for it.
    pub fn client(&self) -> kiri_core::Result<&Client> {
        if let Some(client) = self.client.get() {
            return Ok(client);
        }

        let client = http::client()?;
        Ok(self.client.get_or_init(|| client))
    }
}
