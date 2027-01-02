pub mod eula;
pub mod log;
pub mod properties;

use std::{
    collections::HashSet,
    fs, iter,
    path::{Path, PathBuf},
};

use kiri_meta::{
    libraries,
    loader::LoaderKind,
    profile::{ServerLaunchSpec, ServerProfile, VersionProfile},
    rules::Environment,
    side::Side,
    version::Version,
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

pub enum ServerTarget<'a> {
    Vanilla,
    Loader(&'a VersionProfile),
    Profile(&'a ServerProfile),
}

pub struct ServerLaunch<'a> {
    pub version: &'a Version,
    pub target: ServerTarget<'a>,
    pub instance: &'a Instance,
    pub paths: &'a Paths,
    pub environment: &'a Environment<'a>,
    pub java_executable: &'a Path,
    pub options: &'a LaunchOptions,
}

pub fn ensure_side_supported(loader: LoaderKind, side: Side) -> Result<()> {
    if loader.supports(side) {
        Ok(())
    } else {
        Err(Error::ServerOnlyLoader { loader })
    }
}

impl ServerLaunch<'_> {
    pub fn command(&self) -> Result<LaunchCommand> {
        let game_args = self.game_arguments()?;
        let java_arguments = self
            .instance
            .max_memory_mib
            .map(|mebibytes| format!("-Xmx{mebibytes}M"))
            .into_iter()
            .chain(self.instance.jvm_args.iter().cloned())
            .chain(self.options.jvm_args.iter().cloned())
            .chain(game_args)
            .chain(iter::once(NO_WINDOW.to_owned()))
            .collect();
        let (executable, arguments) =
            wrap_java(self.instance, self.java_executable, java_arguments);
        Ok(LaunchCommand {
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
        })
    }

    fn game_arguments(&self) -> Result<Vec<String>> {
        let jar = self.paths.server_jar(&self.version.id);
        match self.target {
            ServerTarget::Vanilla => Ok(vec![
                format!(
                    "-DbundlerRepoDir={}",
                    text(&self.paths.server_bundle(&self.version.id))
                ),
                "-jar".to_owned(),
                text(&jar),
            ]),
            ServerTarget::Loader(profile) => {
                let mut args = vec![format!(
                    "-DbundlerRepoDir={}",
                    text(&self.paths.server_bundle(&self.version.id))
                )];
                args.extend(self.loader_arguments(profile, &jar));
                Ok(args)
            }
            ServerTarget::Profile(profile) => self.profile_arguments(profile, &jar),
        }
    }

    fn loader_arguments(&self, profile: &VersionProfile, jar: &Path) -> Vec<String> {
        let jvm = profile
            .arguments
            .iter()
            .flat_map(|arguments| expand_conditions(&arguments.jvm, self.environment))
            .map(str::to_owned);
        let classpath: Vec<String> = libraries::classpath_for_side(
            &profile.libraries,
            self.environment,
            &self.paths.libraries(),
            Side::Server,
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

    fn profile_arguments(&self, profile: &ServerProfile, server_jar: &Path) -> Result<Vec<String>> {
        let libraries_dir = self.paths.libraries();
        match &profile.launch {
            ServerLaunchSpec::BundledJar { jar, bundle_dir } => {
                let jar_path = kiri_fs::safe_join(self.paths.root(), jar)?;
                let bundle_path = kiri_fs::safe_join(self.paths.root(), bundle_dir)?;
                Ok(vec![
                    format!("-DbundlerRepoDir={}", text(&bundle_path)),
                    "-jar".to_owned(),
                    text(&jar_path),
                ])
            }
            ServerLaunchSpec::ShimJar { library } => {
                let jar_path = self.paths.safe_library(library)?;
                Ok(vec![
                    format!("-DlibraryDirectory={}", text(&libraries_dir)),
                    "-jar".to_owned(),
                    text(&jar_path),
                ])
            }
            ServerLaunchSpec::ArgsFile { unix, windows } => {
                let (relative, separator) = if self.environment.os == "windows" {
                    (windows.as_deref(), ';')
                } else {
                    (unix.as_deref(), ':')
                };
                let relative = relative.ok_or_else(|| Error::NotInstalled {
                    what: "server argument file",
                    name: profile.id.clone(),
                })?;
                let args_path = self.paths.safe_library(relative)?;
                let contents = fs::read_to_string(&args_path)
                    .map_err(|source| Error::io(&args_path, source))?;
                let tokens = parse_argfile(&contents);
                rewrite_argfile_tokens(tokens, &libraries_dir, separator)
            }
            ServerLaunchSpec::Classpath {
                main_class,
                libraries,
                include_server_jar,
            } => {
                let separator = if self.environment.os == "windows" {
                    ";"
                } else {
                    ":"
                };
                let mut seen = HashSet::new();
                let mut entries =
                    Vec::with_capacity(libraries.len() + usize::from(*include_server_jar));
                for library in libraries {
                    let path = self.paths.safe_library(library)?;
                    if seen.insert(path.clone()) {
                        entries.push(text(&path));
                    }
                }

                if *include_server_jar && seen.insert(server_jar.to_path_buf()) {
                    entries.push(text(server_jar));
                }

                Ok(vec![
                    "-cp".to_owned(),
                    entries.join(separator),
                    main_class.clone(),
                ])
            }
        }
    }
}

pub fn parse_argfile(contents: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut quote: Option<char> = None;
    let mut chars = contents.chars().peekable();

    while let Some(character) = chars.next() {
        if let Some(delimiter) = quote {
            if character == delimiter {
                quote = None;
            } else if character == '\\' {
                match chars.next() {
                    Some('n') => current.push('\n'),
                    Some('r') => current.push('\r'),
                    Some('t') => current.push('\t'),
                    Some('f') => current.push('\x0C'),
                    Some(escaped) => current.push(escaped),
                    None => break,
                }
            } else {
                current.push(character);
            }
        } else if character == '#' && !in_token {
            for skipped in chars.by_ref() {
                if skipped == '\n' {
                    break;
                }
            }
        } else if character.is_whitespace() {
            if in_token {
                tokens.push(std::mem::take(&mut current));
                in_token = false;
            }
        } else if matches!(character, '\'' | '"') {
            quote = Some(character);
            in_token = true;
        } else {
            current.push(character);
            in_token = true;
        }
    }

    if in_token {
        tokens.push(current);
    }

    tokens
}

fn rewrite_argfile_tokens(
    tokens: Vec<String>,
    libraries_dir: &Path,
    separator: char,
) -> Result<Vec<String>> {
    let libs_text = text(libraries_dir);
    let mut result = Vec::with_capacity(tokens.len());
    let mut previous_is_path_flag = false;

    for token in tokens {
        let rewritten = if (token.starts_with("-D") || token.starts_with("--"))
            && let Some((key, value)) = token.split_once('=')
        {
            if value == "libraries" {
                format!("{key}={libs_text}")
            } else if let Some(mapped) =
                rewrite_path_list(value, libraries_dir, &libs_text, separator)?
            {
                format!("{key}={mapped}")
            } else {
                token
            }
        } else if previous_is_path_flag && token == "libraries" {
            libs_text.clone()
        } else if let Some(mapped) =
            rewrite_path_list(&token, libraries_dir, &libs_text, separator)?
        {
            mapped
        } else {
            token
        };

        previous_is_path_flag = matches!(
            rewritten.as_str(),
            "-p" | "--module-path" | "-cp" | "-classpath" | "--class-path"
        );
        result.push(rewritten);
    }

    Ok(result)
}

fn rewrite_path_list(
    value: &str,
    libraries_dir: &Path,
    libs_text: &str,
    separator: char,
) -> Result<Option<String>> {
    let mut changed = false;
    let mut parts = Vec::new();
    for segment in value.split(separator) {
        if let Some(rest) = segment.strip_prefix("libraries/") {
            let normalized = rest.replace('\\', "/");
            kiri_fs::safe_join(libraries_dir, &normalized)?;
            let base = libs_text.trim_end_matches('/');
            parts.push(format!("{base}/{rest}"));
            changed = true;
        } else if let Some(rest) = segment.strip_prefix("libraries\\") {
            let normalized = rest.replace('\\', "/");
            kiri_fs::safe_join(libraries_dir, &normalized)?;
            let base = libs_text.trim_end_matches(['/', '\\']);
            parts.push(format!("{base}\\{rest}"));
            changed = true;
        } else {
            parts.push(segment.to_owned());
        }
    }

    Ok(changed.then(|| parts.join(&separator.to_string())))
}
