pub mod content;
pub mod error;
pub mod install;
pub mod instance;
pub mod launch;
pub mod login;
pub mod migrate;
pub mod modpack;
pub mod progress;
pub mod sync;

use kiri_core::paths::Paths;
use kiri_mods::{content::ContentFiles, manager::ModManager};
use kiri_net::{event::EventSender, http::Client};
use tokio::sync::mpsc::unbounded_channel;

pub use error::{Error, Result};

use crate::progress::{Progress, ProgressSender};

#[derive(Clone, Copy)]
pub struct App<'a> {
    client: &'a Client,
    paths: &'a Paths,
    progress: &'a ProgressSender,
    modrinth_url: Option<&'a str>,
}

impl<'a> App<'a> {
    pub fn new(client: &'a Client, paths: &'a Paths, progress: &'a ProgressSender) -> Self {
        Self {
            client,
            paths,
            progress,
            modrinth_url: None,
        }
    }

    pub fn with_modrinth_url(self, url: &'a str) -> Self {
        Self {
            modrinth_url: Some(url),
            ..self
        }
    }

    fn mod_manager<'m>(&'m self, files: ContentFiles, events: &'m EventSender) -> ModManager<'m> {
        let manager = ModManager::new(self.client, files, events);
        match self.modrinth_url {
            Some(url) => manager.with_base_url(url),
            None => manager,
        }
    }

    fn report(&self, progress: Progress) {
        let _ = self.progress.send(progress);
    }

    async fn download<T>(&self, work: impl AsyncFnOnce(&EventSender) -> Result<T>) -> Result<T> {
        self.report(Progress::DownloadsStarted);
        let (events, mut receiver) = unbounded_channel();
        let working = async move { work(&events).await };
        let forwarding = async {
            while let Some(event) = receiver.recv().await {
                self.report(Progress::Download(event));
            }
        };
        tokio::join!(working, forwarding).0
    }
}
