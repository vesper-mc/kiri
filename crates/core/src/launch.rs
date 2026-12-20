pub mod java;
pub mod profile;
pub mod template;

use std::{
    iter,
    path::{Path, PathBuf},
};

use kiri_auth::account::Session;
use kiri_meta::{
    assets::AssetIndex,
    libraries,
    rules::{self, Environment},
    version::{Argument, Version},
};

use crate::{instance::Instance, paths::Paths};

const LAUNCHER_NAME: &str = "kiri";
const CLASSPATH_SEPARATOR: &str = if cfg!(windows) { ";" } else { ":" };
pub(crate) const LEGACY_JVM_ARGUMENTS: [&str; 5] = [
    "-Djava.library.path=${natives_directory}",
    "-Dminecraft.launcher.brand=${launcher_name}",
    "-Dminecraft.launcher.version=${launcher_version}",
    "-cp",
    "${classpath}",
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchCommand {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
    pub working_directory: PathBuf,
}

pub struct Launch<'a> {
    pub version: &'a Version,
    pub asset_index: &'a AssetIndex,
    pub instance: &'a Instance,
    pub session: &'a Session,
    pub paths: &'a Paths,
    pub environment: &'a Environment,
    pub java_executable: &'a Path,
}

impl Launch<'_> {
    /// Instance memory and JVM arguments come first and are passed through unchanged.
    pub fn command(&self) -> LaunchCommand {
        let placeholders = self.placeholders();
        let expand = |argument: &str| {
            template::substitute(argument, |key| find_placeholder(&placeholders, key))
        };
        let arguments = self
            .instance
            .max_memory_mib
            .map(|mebibytes| format!("-Xmx{mebibytes}M"))
            .into_iter()
            .chain(self.instance.jvm_args.iter().cloned())
            .chain(self.version_jvm_arguments().into_iter().map(&expand))
            .chain(iter::once(self.version.main_class.clone()))
            .chain(self.version_game_arguments().into_iter().map(&expand))
            .collect();

        LaunchCommand {
            executable: self.java_executable.to_path_buf(),
            arguments,
            working_directory: self.paths.instance_game_dir(&self.instance.name),
        }
    }

    fn version_jvm_arguments(&self) -> Vec<&str> {
        match &self.version.arguments {
            Some(arguments) => expand_conditions(&arguments.jvm, self.environment).collect(),
            None => LEGACY_JVM_ARGUMENTS.to_vec(),
        }
    }

    fn version_game_arguments(&self) -> Vec<&str> {
        match (&self.version.arguments, &self.version.minecraft_arguments) {
            (Some(arguments), _) => expand_conditions(&arguments.game, self.environment).collect(),
            (None, Some(legacy)) => legacy.split_whitespace().collect(),
            (None, None) => Vec::new(),
        }
    }

    fn classpath(&self) -> String {
        libraries::classpath(self.version, self.environment, &self.paths.libraries())
            .into_iter()
            .chain(iter::once(self.paths.version_jar(&self.version.id)))
            .map(|jar| text(&jar))
            .collect::<Vec<_>>()
            .join(CLASSPATH_SEPARATOR)
    }

    fn game_assets(&self) -> PathBuf {
        if self.asset_index.map_to_resources {
            self.paths.instance_resources(&self.instance.name)
        } else if self.asset_index.is_virtual {
            self.paths.legacy_assets(&self.version.asset_index.id)
        } else {
            self.paths.assets()
        }
    }

    fn placeholders(&self) -> Vec<(&'static str, String)> {
        let session = self.session;
        vec![
            ("auth_player_name", session.name.clone()),
            (
                "auth_session",
                format!("token:{}:{}", session.access_token, session.uuid),
            ),
            ("auth_uuid", session.uuid.clone()),
            ("auth_access_token", session.access_token.clone()),
            ("auth_xuid", String::new()),
            ("clientid", String::new()),
            ("user_type", session.user_type.to_owned()),
            ("user_properties", "{}".to_owned()),
            ("version_name", self.version.id.clone()),
            ("version_type", self.version.kind.to_string()),
            (
                "game_directory",
                text(&self.paths.instance_game_dir(&self.instance.name)),
            ),
            ("assets_root", text(&self.paths.assets())),
            ("assets_index_name", self.version.asset_index.id.clone()),
            ("game_assets", text(&self.game_assets())),
            (
                "natives_directory",
                text(&self.paths.natives(&self.version.id)),
            ),
            ("library_directory", text(&self.paths.libraries())),
            ("classpath", self.classpath()),
            ("classpath_separator", CLASSPATH_SEPARATOR.to_owned()),
            ("launcher_name", LAUNCHER_NAME.to_owned()),
            ("launcher_version", crate::version().to_owned()),
        ]
    }
}

fn expand_conditions<'a>(
    arguments: &'a [Argument],
    environment: &'a Environment,
) -> impl Iterator<Item = &'a str> {
    arguments
        .iter()
        .flat_map(move |argument| match argument {
            Argument::Plain(value) => std::slice::from_ref(value),
            Argument::Conditional { rules, value } if rules::allows(rules, environment) => {
                value.as_slice()
            }
            Argument::Conditional { .. } => &[],
        })
        .map(String::as_str)
}

fn find_placeholder<'a>(placeholders: &'a [(&str, String)], key: &str) -> Option<&'a str> {
    placeholders
        .iter()
        .find(|(name, _)| *name == key)
        .map(|(_, value)| value.as_str())
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
