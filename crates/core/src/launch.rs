#[cfg(unix)]
pub mod console;
pub mod headless;
pub mod java;
pub mod profile;
pub mod template;

use std::{
    collections::BTreeMap,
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

use crate::{
    instance::{Instance, QuickPlay, Resolution},
    launch::headless::HeadlessMode,
    paths::Paths,
};

const LAUNCHER_NAME: &str = "kiri";
pub(crate) const CLASSPATH_SEPARATOR: &str = if cfg!(windows) { ";" } else { ":" };
pub(crate) const LEGACY_JVM_ARGUMENTS: [&str; 5] = [
    "-Djava.library.path=${natives_directory}",
    "-Dminecraft.launcher.brand=${launcher_name}",
    "-Dminecraft.launcher.version=${launcher_version}",
    "-cp",
    "${classpath}",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolutionOverride {
    Auto,
    Custom(Resolution),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub resolution: Option<ResolutionOverride>,
    pub demo: Option<bool>,
    pub quick_play: Option<QuickPlay>,
    pub quick_play_path: Option<PathBuf>,
    pub jvm_args: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub headless: Option<HeadlessMode>,
    pub game_directory: Option<PathBuf>,
}

impl LaunchOptions {
    pub fn game_directory(&self, instance: &Instance, paths: &Paths) -> PathBuf {
        self.game_directory
            .clone()
            .unwrap_or_else(|| paths.instance_game_dir(&instance.id))
    }

    pub fn resources(&self, instance: &Instance, paths: &Paths) -> PathBuf {
        self.game_directory(instance, paths).join("resources")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchCommand {
    pub executable: PathBuf,
    pub arguments: Vec<String>,
    pub working_directory: PathBuf,
    pub env: BTreeMap<String, String>,
}

pub struct Launch<'a> {
    pub version: &'a Version,
    pub asset_index: &'a AssetIndex,
    pub instance: &'a Instance,
    pub session: &'a Session,
    pub paths: &'a Paths,
    pub environment: &'a Environment<'a>,
    pub java_executable: &'a Path,
    pub options: &'a LaunchOptions,
}

struct EffectiveOptions<'a> {
    resolution: Option<Resolution>,
    demo: bool,
    quick_play: Option<&'a QuickPlay>,
    quick_play_path: Option<&'a Path>,
}

impl Launch<'_> {
    /// Memory and JVM arguments are passed through unchanged, those of `options` last. The headless arguments come before them: the agent cannot change classes that another agent has loaded, and a later JVM option wins.
    pub fn command(&self) -> LaunchCommand {
        let effective = self.effective_options();
        let features = self.features(&effective);
        let environment = self.environment.with_features(&features);
        let placeholders = self.placeholders(&effective, &environment);
        let expand = |argument: &str| {
            template::substitute(argument, |key| find_placeholder(&placeholders, key))
        };
        let java_arguments: Vec<String> = self
            .headless_jvm_arguments()
            .chain(
                self.instance
                    .max_memory_mib
                    .map(|mebibytes| format!("-Xmx{mebibytes}M")),
            )
            .chain(self.instance.jvm_args.iter().cloned())
            .chain(self.options.jvm_args.iter().cloned())
            .chain(
                self.version_jvm_arguments(&environment)
                    .into_iter()
                    .map(&expand),
            )
            .chain(iter::once(self.version.main_class.clone()))
            .chain(
                self.version_game_arguments(&environment)
                    .into_iter()
                    .map(&expand),
            )
            .chain(self.legacy_feature_arguments(&effective))
            .collect();
        let (executable, arguments) =
            wrap_java(self.instance, self.java_executable, java_arguments);
        LaunchCommand {
            executable,
            arguments,
            working_directory: self.options.game_directory(self.instance, self.paths),
            env: self.env(),
        }
    }

    fn headless_jvm_arguments(&self) -> impl Iterator<Item = String> {
        self.options.headless.into_iter().flat_map(|mode| {
            let chosen = self.instance.jvm_args.iter().chain(&self.options.jvm_args);
            iter::once(mode.agent_argument(&self.paths.headless_agent()))
                .chain(mode.light_jvm_arguments(chosen).map(str::to_owned))
        })
    }

    fn env(&self) -> BTreeMap<String, String> {
        let headless = self.options.headless.map(|_| headless::ENV);
        let owned = |(key, value): (&String, &String)| (key.clone(), value.clone());
        self.instance
            .env
            .iter()
            .map(owned)
            .chain(
                headless
                    .into_iter()
                    .flatten()
                    .map(|(key, value)| (key.to_owned(), value.to_owned())),
            )
            .chain(self.options.env.iter().map(owned))
            .collect()
    }

    fn effective_options(&self) -> EffectiveOptions<'_> {
        let resolution = match self.options.resolution {
            Some(ResolutionOverride::Auto) => None,
            Some(ResolutionOverride::Custom(resolution)) => Some(resolution),
            None => self.instance.resolution,
        };
        let demo = self.options.demo.unwrap_or(self.instance.demo);
        let quick_play = self
            .options
            .quick_play
            .as_ref()
            .or(self.instance.quick_play.as_ref());
        let quick_play_path = self
            .options
            .quick_play_path
            .as_deref()
            .or(self.instance.quick_play_path.as_deref());
        EffectiveOptions {
            resolution,
            demo,
            quick_play,
            quick_play_path,
        }
    }

    fn features(&self, effective: &EffectiveOptions<'_>) -> Vec<&'static str> {
        let mut features = self.environment.features.to_vec();
        let mut push = |name: &'static str| {
            if !features.contains(&name) {
                features.push(name);
            }
        };
        if effective.demo {
            push("is_demo_user");
        }

        if effective.resolution.is_some() {
            push("has_custom_resolution");
        }

        if effective.quick_play_path.is_some() {
            push("has_quick_plays_support");
        }

        match effective.quick_play {
            Some(QuickPlay::Singleplayer(_)) => push("is_quick_play_singleplayer"),
            Some(QuickPlay::Multiplayer(_)) => push("is_quick_play_multiplayer"),
            Some(QuickPlay::Realms(_)) => push("is_quick_play_realms"),
            None => {}
        }

        features
    }

    fn version_jvm_arguments(&self, environment: &Environment<'_>) -> Vec<&str> {
        match &self.version.arguments {
            Some(arguments) => expand_conditions(&arguments.jvm, environment).collect(),
            None => LEGACY_JVM_ARGUMENTS.to_vec(),
        }
    }

    fn version_game_arguments(&self, environment: &Environment<'_>) -> Vec<&str> {
        match (&self.version.arguments, &self.version.minecraft_arguments) {
            (Some(arguments), _) => expand_conditions(&arguments.game, environment).collect(),
            (None, Some(legacy)) => legacy.split_whitespace().collect(),
            (None, None) => Vec::new(),
        }
    }

    fn legacy_feature_arguments(&self, effective: &EffectiveOptions<'_>) -> Vec<String> {
        if self.version.arguments.is_some() {
            return Vec::new();
        }

        let mut arguments = Vec::new();
        if effective.demo {
            arguments.push("--demo".to_owned());
        }

        if let Some(resolution) = effective.resolution {
            arguments.push("--width".to_owned());
            arguments.push(resolution.width.to_string());
            arguments.push("--height".to_owned());
            arguments.push(resolution.height.to_string());
        }

        if let Some(QuickPlay::Multiplayer(address)) = effective.quick_play {
            let (host, port) = split_host_port(address);
            arguments.push("--server".to_owned());
            arguments.push(host.to_owned());
            if let Some(port) = port {
                arguments.push("--port".to_owned());
                arguments.push(port.to_owned());
            }
        }

        arguments
    }

    fn classpath(&self, environment: &Environment<'_>) -> String {
        libraries::classpath(
            &self.version.libraries,
            environment,
            &self.paths.libraries(),
        )
        .into_iter()
        .chain(iter::once(self.paths.version_jar(&self.version.id)))
        .map(|jar| text(&jar))
        .collect::<Vec<_>>()
        .join(CLASSPATH_SEPARATOR)
    }

    fn game_assets(&self) -> PathBuf {
        if self.asset_index.map_to_resources {
            self.options.resources(self.instance, self.paths)
        } else if self.asset_index.is_virtual {
            self.paths.legacy_assets(&self.version.asset_index.id)
        } else {
            self.paths.assets()
        }
    }

    fn placeholders(
        &self,
        effective: &EffectiveOptions<'_>,
        environment: &Environment<'_>,
    ) -> Vec<(&'static str, String)> {
        let session = self.session;
        let mut placeholders = vec![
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
                text(&self.options.game_directory(self.instance, self.paths)),
            ),
            ("assets_root", text(&self.paths.assets())),
            ("assets_index_name", self.version.asset_index.id.clone()),
            ("game_assets", text(&self.game_assets())),
            (
                "natives_directory",
                text(&self.paths.natives(&self.version.id)),
            ),
            ("library_directory", text(&self.paths.libraries())),
            ("classpath", self.classpath(environment)),
            ("classpath_separator", CLASSPATH_SEPARATOR.to_owned()),
            ("launcher_name", LAUNCHER_NAME.to_owned()),
            ("launcher_version", crate::version().to_owned()),
        ];
        if let Some(resolution) = effective.resolution {
            placeholders.push(("resolution_width", resolution.width.to_string()));
            placeholders.push(("resolution_height", resolution.height.to_string()));
        }

        if let Some(path) = effective.quick_play_path {
            placeholders.push(("quickPlayPath", text(path)));
        }

        match effective.quick_play {
            Some(QuickPlay::Singleplayer(world)) => {
                placeholders.push(("quickPlaySingleplayer", world.clone()));
            }
            Some(QuickPlay::Multiplayer(address)) => {
                placeholders.push(("quickPlayMultiplayer", address.clone()));
            }
            Some(QuickPlay::Realms(id)) => {
                placeholders.push(("quickPlayRealms", id.clone()));
            }
            None => {}
        }

        placeholders
    }
}

pub(crate) fn wrap_java(
    instance: &Instance,
    java_executable: &Path,
    java_arguments: Vec<String>,
) -> (PathBuf, Vec<String>) {
    match instance.wrapper_command.split_first() {
        Some((wrapper, rest)) => (
            PathBuf::from(wrapper),
            rest.iter()
                .cloned()
                .chain(iter::once(text(java_executable)))
                .chain(java_arguments)
                .collect(),
        ),
        None => (java_executable.to_path_buf(), java_arguments),
    }
}

fn split_host_port(address: &str) -> (&str, Option<&str>) {
    if let Some(rest) = address.strip_prefix('[')
        && let Some((host, after)) = rest.split_once(']')
    {
        return (host, after.strip_prefix(':'));
    }

    match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => (host, Some(port)),
        _ => (address, None),
    }
}

pub(crate) fn expand_conditions<'a>(
    arguments: &'a [Argument],
    environment: &Environment<'_>,
) -> impl Iterator<Item = &'a str> {
    let environment = *environment;
    arguments
        .iter()
        .flat_map(move |argument| match argument {
            Argument::Plain(value) => std::slice::from_ref(value),
            Argument::Conditional { rules, value } if rules::allows(rules, &environment) => {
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

pub(crate) fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
