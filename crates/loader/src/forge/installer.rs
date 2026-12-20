use std::{
    borrow::Cow,
    collections::HashMap,
    fs::{self, File},
    io::{self, Read},
    mem::DropGuard,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use kiri_meta::{
    forge::{InstallProfile, LegacyInstallProfile, ModernInstallProfile, Processor},
    libraries,
    loader::LoaderKind,
    maven::MavenCoordinate,
    profile::VersionProfile,
    rules::Environment,
    version::Library,
};
use kiri_net::{
    download::{Download, download_file, file_matches_sha1},
    event::EventSender,
};
use tokio::process::Command;
use zip::ZipArchive;

use crate::{
    error::{Error, Result},
    install_libraries,
    paths::LoaderPaths,
};

use super::versions::{Endpoints, fetch_versions_from, resolve_version};

const CLASSPATH_SEPARATOR: &str = if cfg!(windows) { ";" } else { ":" };

pub(crate) struct ModernInstallTarget<'a> {
    pub loader: &'static str,
    pub game_version: &'a str,
    pub installer_path: &'a Path,
    pub profile_path: &'a Path,
    pub data_dir: &'a Path,
    pub marker_path: &'a Path,
    pub java_executable: &'a Path,
}

pub struct ForgeInstaller<'a> {
    client: &'a reqwest::Client,
    paths: &'a LoaderPaths,
    events: &'a EventSender,
    environment: Environment<'static>,
    endpoints: Endpoints,
}

impl<'a> ForgeInstaller<'a> {
    pub fn new(
        client: &'a reqwest::Client,
        paths: &'a LoaderPaths,
        events: &'a EventSender,
    ) -> Self {
        Self {
            client,
            paths,
            events,
            environment: Environment::host(),
            endpoints: Endpoints::production(),
        }
    }

    pub fn with_endpoints(self, endpoints: Endpoints) -> Self {
        Self { endpoints, ..self }
    }

    pub async fn install(
        &self,
        game_version: &str,
        forge_version: &str,
        java_executable: &Path,
    ) -> Result<VersionProfile> {
        let installer_path = self.paths.forge_installer(game_version, forge_version)?;
        let profile_path =
            self.paths
                .loader_profile(LoaderKind::Forge, game_version, forge_version)?;
        self.ensure_installer_jar(game_version, forge_version, &installer_path)
            .await?;

        let installer_bytes = installer_path.clone();
        let install_profile =
            tokio::task::spawn_blocking(move || read_install_profile(&installer_bytes, "Forge"))
                .await??;
        match install_profile {
            InstallProfile::Legacy(legacy) => {
                self.install_legacy(&legacy, &installer_path, &profile_path)
                    .await
            }
            InstallProfile::Modern(modern) => {
                let data_dir = self.paths.forge_data_dir(game_version, forge_version)?;
                let marker_path = self.paths.forge_marker(game_version, forge_version)?;
                install_modern(
                    self.client,
                    self.paths,
                    self.events,
                    &self.environment,
                    &modern,
                    ModernInstallTarget {
                        loader: "Forge",
                        game_version,
                        installer_path: &installer_path,
                        profile_path: &profile_path,
                        data_dir: &data_dir,
                        marker_path: &marker_path,
                        java_executable,
                    },
                )
                .await
            }
        }
    }

    async fn ensure_installer_jar(
        &self,
        game_version: &str,
        forge_version: &str,
        installer_path: &Path,
    ) -> Result<()> {
        if has_valid_zip(installer_path).await {
            return Ok(());
        }

        let _ = fs::remove_file(installer_path);

        let versions =
            fetch_versions_from(self.client, self.paths, &self.endpoints, game_version).await?;
        let resolved = resolve_version(&versions, Some(forge_version), game_version)?;
        let maven_version = &resolved.maven_version;
        let url = format!(
            "{}/net/minecraftforge/forge/{maven_version}/forge-{maven_version}-installer.jar",
            self.endpoints.maven_base.trim_end_matches('/')
        );
        download_file(
            self.client,
            &Download {
                url: Cow::Owned(url),
                path: installer_path.to_path_buf(),
                sha1: None,
                size: None,
            },
            self.events,
        )
        .await?;
        Ok(())
    }

    async fn install_legacy(
        &self,
        legacy: &LegacyInstallProfile,
        installer_path: &Path,
        profile_path: &Path,
    ) -> Result<VersionProfile> {
        let installer_clone = installer_path.to_path_buf();
        let profile_clone = profile_path.to_path_buf();
        let paths = self.paths.clone();
        let file_path = legacy.install.file_path.clone();
        let install_coord = legacy.install.path.clone();

        let cancelled = Arc::new(AtomicBool::new(false));
        let guard = DropGuard::new(Arc::clone(&cancelled), |flag| {
            flag.store(true, Ordering::Relaxed);
        });
        tokio::task::spawn_blocking(move || {
            let mut archive = open_zip(&installer_clone)?;
            extract_maven_entries(&mut archive, &paths, &cancelled)?;
            let coord = MavenCoordinate::parse(&install_coord)?;
            let target = paths.safe_library(&coord.path())?;
            let primary_entry = file_path.trim_start_matches('/');
            let fallback_entry = format!("maven/{}", coord.path());
            let jar_bytes = read_zip_entry(&mut archive, primary_entry, "Forge")
                .or_else(|_| read_zip_entry(&mut archive, &fallback_entry, "Forge"))
                .map_err(|_| Error::Installer {
                    loader: "Forge",
                    detail: format!("missing bundled Forge jar {primary_entry}"),
                })?;
            write_file(&target, &jar_bytes)?;

            let raw_profile = read_zip_entry(&mut archive, "install_profile.json", "Forge")?;
            let raw_value: serde_json::Value = serde_json::from_slice(&raw_profile)?;
            let version_info_value =
                raw_value
                    .get("versionInfo")
                    .ok_or_else(|| Error::Installer {
                        loader: "Forge",
                        detail: "missing versionInfo in legacy install_profile.json".to_owned(),
                    })?;
            write_file(
                &profile_clone,
                &serde_json::to_vec_pretty(version_info_value)?,
            )
        })
        .await??;
        DropGuard::dismiss(guard);

        install_libraries(
            self.client,
            self.paths,
            self.events,
            &self.environment,
            &legacy.version_info.libraries,
        )
        .await?;
        Ok(legacy.version_info.clone())
    }
}

pub(crate) async fn has_valid_zip(path: &Path) -> bool {
    if !fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0) {
        return false;
    }

    let candidate = path.to_path_buf();
    tokio::task::spawn_blocking(move || open_zip(&candidate).is_ok())
        .await
        .unwrap_or(false)
}

pub(crate) async fn install_modern(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    events: &EventSender,
    environment: &Environment<'_>,
    modern: &ModernInstallProfile,
    target: ModernInstallTarget<'_>,
) -> Result<VersionProfile> {
    let json_entry = if modern.json.is_empty() {
        "version.json".to_owned()
    } else {
        modern.json.trim_start_matches('/').to_owned()
    };
    let installer_clone = target.installer_path.to_path_buf();
    let profile_clone = target.profile_path.to_path_buf();
    let paths_clone = paths.clone();
    let loader = target.loader;
    let cancelled = Arc::new(AtomicBool::new(false));
    let guard = DropGuard::new(Arc::clone(&cancelled), |flag| {
        flag.store(true, Ordering::Relaxed);
    });
    let version_profile = tokio::task::spawn_blocking(move || {
        let mut archive = open_zip(&installer_clone)?;
        let version_bytes = read_zip_entry(&mut archive, &json_entry, loader)?;
        let version_profile: VersionProfile = serde_json::from_slice(&version_bytes)?;
        write_file(&profile_clone, &version_bytes)?;
        extract_maven_entries(&mut archive, &paths_clone, &cancelled)?;
        Ok::<_, Error>(version_profile)
    })
    .await??;
    DropGuard::dismiss(guard);

    let mut all_libraries = modern.libraries.clone();
    all_libraries.extend(version_profile.libraries.iter().cloned());
    install_libraries(client, paths, events, environment, &all_libraries).await?;

    let data = build_data_map(
        paths,
        modern,
        target.game_version,
        target.installer_path,
        target.data_dir,
        loader,
    )
    .await?;
    let client_processors: Vec<&Processor> = modern
        .processors
        .iter()
        .filter(|processor| {
            processor.sides.is_empty() || processor.sides.iter().any(|side| side == "client")
        })
        .collect();
    if is_modern_up_to_date(
        &client_processors,
        &version_profile.libraries,
        &data,
        paths,
        target.marker_path,
    ) {
        return Ok(version_profile);
    }

    for processor in client_processors {
        run_processor(paths, processor, &data, target.java_executable, loader).await?;
    }

    write_file(target.marker_path, b"ok")?;
    Ok(version_profile)
}

async fn build_data_map(
    paths: &LoaderPaths,
    modern: &ModernInstallProfile,
    game_version: &str,
    installer_path: &Path,
    data_dir: &Path,
    loader: &'static str,
) -> Result<HashMap<String, String>> {
    let mut data = HashMap::new();
    data.insert("SIDE".to_owned(), "client".to_owned());
    data.insert(
        "MINECRAFT_JAR".to_owned(),
        path_text(&paths.version_jar(game_version)),
    );
    data.insert("ROOT".to_owned(), path_text(paths.root()));
    data.insert("INSTALLER".to_owned(), path_text(installer_path));
    data.insert("LIBRARY_DIR".to_owned(), path_text(&paths.libraries()));

    let entries: Vec<(String, String)> = modern
        .data
        .iter()
        .map(|(key, value)| (key.clone(), value.client.clone()))
        .collect();
    let paths = paths.clone();
    let installer = installer_path.to_path_buf();
    let data_dir = data_dir.to_path_buf();
    let cancelled = Arc::new(AtomicBool::new(false));
    let guard = DropGuard::new(Arc::clone(&cancelled), |flag| {
        flag.store(true, Ordering::Relaxed);
    });
    let resolved = tokio::task::spawn_blocking(move || {
        let mut archive = open_zip(&installer)?;
        let mut resolved = Vec::with_capacity(entries.len());
        for (key, value) in entries {
            if cancelled.load(Ordering::Relaxed) {
                return Err(Error::io(
                    &data_dir,
                    io::Error::new(io::ErrorKind::Interrupted, "cancelled"),
                ));
            }

            let mapped = if let Some(inner) = strip_wrapped(&value, '[', ']') {
                path_text(&paths.safe_library(&MavenCoordinate::parse(inner)?.path())?)
            } else if let Some(literal) = strip_wrapped(&value, '\'', '\'') {
                literal.to_owned()
            } else if let Some(entry_name) = value.strip_prefix('/') {
                let target = kiri_fs::safe_join(&data_dir, entry_name)?;
                let bytes = read_zip_entry(&mut archive, entry_name, loader)?;
                write_file(&target, &bytes)?;
                path_text(&target)
            } else {
                value
            };
            resolved.push((key, mapped));
        }

        Ok::<_, Error>(resolved)
    })
    .await??;
    DropGuard::dismiss(guard);

    for (key, value) in resolved {
        data.insert(key, value);
    }

    Ok(data)
}

async fn run_processor(
    paths: &LoaderPaths,
    processor: &Processor,
    data: &HashMap<String, String>,
    java_executable: &Path,
    loader: &'static str,
) -> Result<()> {
    let outputs = resolve_outputs(processor, data, paths)?;
    if !outputs.is_empty() && all_outputs_match(&outputs) {
        return Ok(());
    }

    for (output_path, _) in &outputs {
        if let Some(parent) = output_path.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }
    }

    let jar_coord = MavenCoordinate::parse(&processor.jar)?;
    let jar_path = paths.safe_library(&jar_coord.path())?;
    let jar_for_manifest = jar_path.clone();
    let main_class =
        tokio::task::spawn_blocking(move || read_main_class(&jar_for_manifest, loader)).await??;

    let mut classpath = vec![path_text(&jar_path)];
    for dependency in &processor.classpath {
        let coord = MavenCoordinate::parse(dependency)?;
        classpath.push(path_text(&paths.safe_library(&coord.path())?));
    }

    let mut args = Vec::with_capacity(processor.args.len());
    for raw_arg in &processor.args {
        args.push(resolve_arg(raw_arg, data, paths)?);
    }

    let output = Command::new(java_executable)
        .arg("-cp")
        .arg(classpath.join(CLASSPATH_SEPARATOR))
        .arg(&main_class)
        .args(&args)
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|source| Error::io(java_executable, source))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let detail = if !stderr.trim().is_empty() {
            stderr.trim().to_owned()
        } else if !stdout.trim().is_empty() {
            stdout.trim().to_owned()
        } else {
            format!("exited with status {}", output.status)
        };
        return Err(Error::Processor {
            loader,
            processor: processor.jar.clone(),
            detail,
        });
    }

    for (output_path, expected_sha1) in outputs {
        if !file_matches_sha1(&output_path, &expected_sha1) {
            return Err(kiri_net::Error::HashMismatch { path: output_path }.into());
        }
    }

    Ok(())
}

pub(crate) fn read_install_profile(
    installer_path: &Path,
    loader: &'static str,
) -> Result<InstallProfile> {
    let mut archive = open_zip(installer_path)?;
    let bytes = read_zip_entry(&mut archive, "install_profile.json", loader)?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn open_zip(path: &Path) -> Result<ZipArchive<File>> {
    let file = File::open(path).map_err(|source| Error::io(path, source))?;
    ZipArchive::new(file).map_err(|source| Error::Zip {
        path: path.to_path_buf(),
        source,
    })
}

fn read_zip_entry(
    archive: &mut ZipArchive<File>,
    name: &str,
    loader: &'static str,
) -> Result<Vec<u8>> {
    let mut entry = archive.by_name(name).map_err(|_| Error::Installer {
        loader,
        detail: format!("missing entry {name}"),
    })?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|source| Error::io(name, source))?;
    Ok(bytes)
}

fn extract_maven_entries(
    archive: &mut ZipArchive<File>,
    paths: &LoaderPaths,
    cancelled: &AtomicBool,
) -> Result<()> {
    for index in 0..archive.len() {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::io(
                paths.libraries(),
                io::Error::new(io::ErrorKind::Interrupted, "cancelled"),
            ));
        }

        let mut entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: paths.libraries(),
            source,
        })?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }

        let Some(relative) = entry
            .enclosed_name()
            .and_then(|path| path.to_str().map(str::to_owned))
            .and_then(|name| name.strip_prefix("maven/").map(str::to_owned))
        else {
            continue;
        };
        if relative.is_empty() {
            continue;
        }

        let target = paths.safe_library(&relative)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        kiri_fs::write_reader(&target, &mut entry).map_err(|source| Error::io(&target, source))?;
    }

    Ok(())
}

fn read_main_class(jar_path: &Path, loader: &'static str) -> Result<String> {
    let mut archive = open_zip(jar_path)?;
    let manifest_bytes = read_zip_entry(&mut archive, "META-INF/MANIFEST.MF", loader)?;
    let manifest = String::from_utf8_lossy(&manifest_bytes);
    let mut unfolded = Vec::<String>::new();
    for raw_line in manifest.lines() {
        let line = raw_line.trim_end_matches('\r');
        if let Some(continuation) = line.strip_prefix(' ') {
            if let Some(previous) = unfolded.last_mut() {
                previous.push_str(continuation);
            }
        } else {
            unfolded.push(line.to_owned());
        }
    }

    unfolded
        .into_iter()
        .find_map(|line| {
            line.strip_prefix("Main-Class:")
                .map(|value| value.trim().to_owned())
        })
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::Installer {
            loader,
            detail: format!("missing Main-Class in {}", jar_path.display()),
        })
}

fn resolve_outputs(
    processor: &Processor,
    data: &HashMap<String, String>,
    paths: &LoaderPaths,
) -> Result<Vec<(PathBuf, String)>> {
    processor
        .outputs
        .iter()
        .map(|(key, value)| {
            let path = resolve_arg(key, data, paths)?;
            let sha1 = substitute_data(value, data);
            Ok((PathBuf::from(path), sha1))
        })
        .collect()
}

fn all_outputs_match(outputs: &[(PathBuf, String)]) -> bool {
    outputs
        .iter()
        .all(|(path, sha1)| file_matches_sha1(path, sha1))
}

fn is_modern_up_to_date(
    client_processors: &[&Processor],
    runtime_libraries: &[Library],
    data: &HashMap<String, String>,
    paths: &LoaderPaths,
    marker: &Path,
) -> bool {
    let mut checked_any = false;
    for processor in client_processors {
        let Ok(outputs) = resolve_outputs(processor, data, paths) else {
            return false;
        };
        if !outputs.is_empty() {
            checked_any = true;
            if !all_outputs_match(&outputs) {
                return false;
            }
        }
    }

    for library in runtime_libraries {
        if let Some(artifact) = libraries::main_artifact(library)
            && artifact.download.url.is_empty()
        {
            checked_any = true;
            let Ok(path) = paths.safe_library(&artifact.path) else {
                return false;
            };
            if !file_matches_sha1(&path, &artifact.download.sha1) {
                return false;
            }
        }
    }

    if checked_any {
        true
    } else {
        client_processors.is_empty() || marker.is_file()
    }
}

fn resolve_arg(raw: &str, data: &HashMap<String, String>, paths: &LoaderPaths) -> Result<String> {
    if let Some(inner) = strip_wrapped(raw, '[', ']') {
        let coord = MavenCoordinate::parse(inner)?;
        return Ok(path_text(&paths.safe_library(&coord.path())?));
    }

    if let Some(literal) = strip_wrapped(raw, '\'', '\'') {
        return Ok(literal.to_owned());
    }

    Ok(substitute_data(raw, data))
}

fn substitute_data(text: &str, data: &HashMap<String, String>) -> String {
    let mut result = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('{') {
        result.push_str(&rest[..open]);
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            result.push_str(&rest[open..]);
            return result;
        };
        let key = &after_open[..close];
        match data.get(key) {
            Some(value) => result.push_str(value),
            None => {
                result.push('{');
                result.push_str(key);
                result.push('}');
            }
        }
        rest = &after_open[close + 1..];
    }

    result.push_str(rest);
    match strip_wrapped(&result, '\'', '\'') {
        Some(inner) => inner.to_owned(),
        None => result,
    }
}

fn strip_wrapped(value: &str, open: char, close: char) -> Option<&str> {
    value.strip_prefix(open)?.strip_suffix(close)
}

fn write_file(target: &Path, contents: &[u8]) -> Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
    }

    kiri_fs::write(target, contents).map_err(|source| Error::io(target, source))
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}
