pub mod eula;
pub mod log;
pub mod properties;

use std::{
    iter,
    path::{Path, PathBuf},
};

use kiri_meta::{
    libraries, loader::LoaderKind, profile::VersionProfile, rules::Environment, version::Version,
};

use crate::{
    error::{Error, Result},
    instance::Instance,
    launch::{
        CLASSPATH_SEPARATOR, LaunchCommand, LaunchOptions, expand_conditions, text, wrap_java,
    },
    paths::Paths,
};

const NO_WINDOW: &str = "nogui";

pub struct ServerLaunch<'a> {
    pub version: &'a Version,
    pub loader_profile: Option<&'a VersionProfile>,
    pub instance: &'a Instance,
    pub paths: &'a Paths,
    pub environment: &'a Environment<'a>,
    pub java_executable: &'a Path,
    pub options: &'a LaunchOptions,
}

pub fn ensure_loader_supported(loader: LoaderKind) -> Result<()> {
    match loader {
        LoaderKind::Fabric | LoaderKind::Quilt => Ok(()),
        LoaderKind::Forge | LoaderKind::NeoForge => Err(Error::ServerLoaderUnsupported { loader }),
    }
}

impl ServerLaunch<'_> {
    pub fn command(&self) -> LaunchCommand {
        let java_arguments = self
            .instance
            .max_memory_mib
            .map(|mebibytes| format!("-Xmx{mebibytes}M"))
            .into_iter()
            .chain(self.instance.jvm_args.iter().cloned())
            .chain(self.options.jvm_args.iter().cloned())
            .chain(iter::once(format!(
                "-DbundlerRepoDir={}",
                text(&self.paths.server_bundle(&self.version.id))
            )))
            .chain(self.game_arguments())
            .chain(iter::once(NO_WINDOW.to_owned()))
            .collect();
        let (executable, arguments) =
            wrap_java(self.instance, self.java_executable, java_arguments);
        LaunchCommand {
            executable,
            arguments,
            working_directory: self.options.game_directory(self.instance, self.paths),
            env: self
                .instance
                .env
                .iter()
                .chain(&self.options.env)
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        }
    }

    fn game_arguments(&self) -> Vec<String> {
        let jar = self.paths.server_jar(&self.version.id);
        match self.loader_profile {
            Some(profile) => self.loader_arguments(profile, &jar),
            None => vec!["-jar".to_owned(), text(&jar)],
        }
    }

    fn loader_arguments(&self, profile: &VersionProfile, jar: &Path) -> Vec<String> {
        let jvm = profile
            .arguments
            .iter()
            .flat_map(|arguments| expand_conditions(&arguments.jvm, self.environment))
            .map(str::to_owned);
        let classpath: Vec<String> = libraries::classpath(
            &profile.libraries,
            self.environment,
            &self.paths.libraries(),
        )
        .iter()
        .map(|library: &PathBuf| text(library))
        .collect();
        jvm.chain([
            format!("-Dfabric.gameJarPath={}", text(jar)),
            format!("-Dloader.gameJarPath={}", text(jar)),
            "-cp".to_owned(),
            classpath.join(CLASSPATH_SEPARATOR),
        ])
        .chain(profile.main_class.clone())
        .collect()
    }
}
