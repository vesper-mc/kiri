use std::path::Path;

use kiri_core::{game_file::GameFileKind, instance::Instance};
use serde::Serialize;

const LATEST_LOG: &str = "latest.log";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum StartedProcess {
    Java,
    Wrapper,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchInfo<'a> {
    pub instance: &'a str,
    pub pid: u32,
    pub process: StartedProcess,
    pub game_directory: String,
    pub log_file: String,
}

impl<'a> LaunchInfo<'a> {
    pub fn new(instance: &'a Instance, pid: u32, game_directory: &Path) -> Self {
        let log_file = game_directory
            .join(GameFileKind::Log.directory())
            .join(LATEST_LOG);
        Self {
            instance: &instance.name,
            pid,
            process: if instance.wrapper_command.is_empty() {
                StartedProcess::Java
            } else {
                StartedProcess::Wrapper
            },
            game_directory: game_directory.to_string_lossy().into_owned(),
            log_file: log_file.to_string_lossy().into_owned(),
        }
    }
}
