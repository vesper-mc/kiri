use std::path::PathBuf;

use kiri_auth::account::Session;
use kiri_core::{
    client,
    game_run::ReservedRun,
    instance::Instance,
    launch::{LaunchCommand, LaunchOptions},
    launcher::Launcher,
};

use crate::{App, error::Result};

#[derive(Clone, Copy, Debug)]
pub struct LaunchRequest<'a> {
    pub instance: &'a Instance,
    /// `None` for a server.
    pub session: Option<&'a Session>,
    pub client: Option<&'a str>,
    pub options: &'a LaunchOptions,
    pub default_memory_mib: Option<u32>,
    pub offline: bool,
}

pub struct PreparedLaunch {
    pub run: ReservedRun,
    pub command: LaunchCommand,
}

impl App<'_> {
    /// The command that `prepare_launch` would return, without reserving the instance.
    pub async fn preview_launch(&self, request: LaunchRequest<'_>) -> Result<LaunchCommand> {
        let directory = request
            .client
            .map(|client| self.paths.instance_client_dir(&request.instance.id, client))
            .transpose()?;
        self.launch_command(request, directory).await
    }

    pub async fn prepare_launch(&self, request: LaunchRequest<'_>) -> Result<PreparedLaunch> {
        let paths = self.paths.clone();
        let instance = request.instance.clone();
        let client = request.client.map(str::to_owned);
        let run = tokio::task::spawn_blocking(move || {
            ReservedRun::new(&paths, &instance, client.as_deref())
        })
        .await??;
        let directory = match request.client {
            Some(client) => {
                let paths = self.paths.clone();
                let instance = request.instance.clone();
                let client = client.to_owned();
                let prepared = tokio::task::spawn_blocking(move || {
                    client::prepare_directory(&paths, &instance, &client)
                })
                .await??;
                Some(prepared)
            }
            None => None,
        };
        let command = self.launch_command(request, directory).await?;
        Ok(PreparedLaunch { run, command })
    }

    async fn launch_command(
        &self,
        request: LaunchRequest<'_>,
        game_directory: Option<PathBuf>,
    ) -> Result<LaunchCommand> {
        let mut instance = request.instance.clone();
        instance.max_memory_mib = instance.max_memory_mib.or(request.default_memory_mib);
        let options = LaunchOptions {
            game_directory,
            ..request.options.clone()
        };
        self.download(async |events| {
            let launcher =
                Launcher::new(self.client, self.paths, events).with_offline(request.offline);
            let command = match request.session {
                Some(session) => launcher.prepare(&instance, session, &options).await?,
                None => launcher.prepare_server(&instance, &options).await?,
            };
            Ok(command)
        })
        .await
    }
}
