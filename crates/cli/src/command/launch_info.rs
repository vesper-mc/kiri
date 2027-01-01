use std::path::Path;

pub use kiri_core::running::StartedProcess;
use kiri_core::{game_file::GameFileKind, instance::Instance};
use serde::Serialize;

const LATEST_LOG: &str = "latest.log";

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchInfo<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<&'a str>,
    pub instance: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client: Option<&'a str>,
    pub pid: u32,
    pub process: StartedProcess,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub background: bool,
    pub game_directory: String,
    pub log_file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_log: Option<String>,
}

impl<'a> LaunchInfo<'a> {
    pub fn new(instance: &'a Instance, pid: u32, game_directory: &Path) -> Self {
        Self {
            id: None,
            instance: &instance.name,
            client: None,
            pid,
            process: StartedProcess::of(instance),
            background: false,
            game_directory: game_directory.to_string_lossy().into_owned(),
            log_file: latest_log(game_directory),
            output_log: None,
        }
    }

    pub fn background(
        instance: &'a Instance,
        id: &'a str,
        pid: u32,
        client: Option<&'a str>,
        game_directory: &Path,
        output_log: &Path,
    ) -> Self {
        Self {
            id: Some(id),
            instance: &instance.name,
            client,
            pid,
            process: StartedProcess::of(instance),
            background: true,
            game_directory: game_directory.to_string_lossy().into_owned(),
            log_file: latest_log(game_directory),
            output_log: Some(output_log.to_string_lossy().into_owned()),
        }
    }
}

fn latest_log(game_directory: &Path) -> String {
    game_directory
        .join(GameFileKind::Log.directory())
        .join(LATEST_LOG)
        .to_string_lossy()
        .into_owned()
}
