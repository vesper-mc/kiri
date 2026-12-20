use std::{
    borrow::Cow,
    cmp::Ordering,
    collections::HashMap,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use kiri_meta::{
    forge::{InstallProfile, LegacyInstallProfile, ModernInstallProfile, Processor, Promotions},
    profile::VersionProfile,
    version::Library,
};
use tokio::process::Command;
use zip::ZipArchive;

use crate::{
    cache,
    download::{Download, download_file, file_matches_sha1},
    error::{Error, Result},
    event::EventSender,
    file, install, libraries,
    loader::LoaderKind,
    maven::MavenCoordinate,
    paths::{self, Paths},
    rules::Environment,
};

const PROMOTIONS_URL: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const MAVEN_METADATA_URL: &str =
    "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
const MAVEN_BASE_URL: &str = "https://maven.minecraftforge.net";
const CACHE_MAX_AGE: Duration = Duration::from_secs(10 * 60);
const CLASSPATH_SEPARATOR: &str = if cfg!(windows) { ";" } else { ":" };

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    pub promotions: String,
    pub maven_metadata: String,
    pub maven_base: String,
}

impl Endpoints {
    pub fn production() -> Self {
        Self {
            promotions: PROMOTIONS_URL.to_owned(),
            maven_metadata: MAVEN_METADATA_URL.to_owned(),
            maven_base: MAVEN_BASE_URL.to_owned(),
        }
    }

    pub fn under(base_url: &str) -> Self {
        let base = base_url.trim_end_matches('/');
        Self {
            promotions: format!("{base}/promotions_slim.json"),
            maven_metadata: format!("{base}/maven-metadata.xml"),
            maven_base: base.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForgeVersion {
    pub version: String,
    pub maven_version: String,
    pub recommended: bool,
    pub latest: bool,
}

pub fn parse_maven_metadata(xml: &str, game_version: &str) -> Vec<(String, String)> {
    let prefix = format!("{game_version}-");
    let mut versions = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<version>") {
        let after_start = &rest[start + "<version>".len()..];
        let Some(end) = after_start.find("</version>") else {
            break;
        };
        let maven_version = after_start[..end].trim();
        rest = &after_start[end + "</version>".len()..];
        if let Some(after_game) = maven_version.strip_prefix(&prefix) {
            let short = after_game
                .split_once('-')
                .map_or(after_game, |(version, _)| version);
            versions.push((short.to_owned(), maven_version.to_owned()));
        }
    }

    versions.sort_by(|left, right| compare_versions(&right.0, &left.0));
    versions
}

pub async fn fetch_versions(
    client: &reqwest::Client,
    paths: &Paths,
    game_version: &str,
) -> Result<Vec<ForgeVersion>> {
    fetch_versions_from(client, paths, &Endpoints::production(), game_version).await
}

pub async fn fetch_versions_from(
    client: &reqwest::Client,
    paths: &Paths,
    endpoints: &Endpoints,
    game_version: &str,
) -> Result<Vec<ForgeVersion>> {
    let metadata_xml = cache::load_or_fetch_with(
        client,
        &endpoints.maven_metadata,
        &paths.cache().join("forge_maven_metadata.xml"),
        CACHE_MAX_AGE,
        |bytes| {
            String::from_utf8(bytes.to_vec()).map_err(|error| Error::ForgeInstaller {
                detail: format!("invalid UTF-8 in Forge maven metadata: {error}"),
            })
        },
    )
    .await?;
    let promos: Promotions = cache::load_or_fetch(
        client,
        &endpoints.promotions,
        &paths.cache().join("forge_promotions.json"),
        CACHE_MAX_AGE,
    )
    .await
    .unwrap_or_else(|error| {
        tracing::warn!(%error, "could not fetch Forge promotions");
        Promotions::default()
    });

    Ok(forge_versions(&metadata_xml, &promos, game_version))
}

pub fn cached_versions(paths: &Paths, game_version: &str) -> Vec<ForgeVersion> {
    let Ok(metadata_xml) = fs::read_to_string(paths.cache().join("forge_maven_metadata.xml"))
    else {
        return Vec::new();
    };
    let promos = fs::read(paths.cache().join("forge_promotions.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    forge_versions(&metadata_xml, &promos, game_version)
}

fn forge_versions(
    metadata_xml: &str,
    promos: &Promotions,
    game_version: &str,
) -> Vec<ForgeVersion> {
    let recommended_key = format!("{game_version}-recommended");
    let latest_key = format!("{game_version}-latest");
    let recommended = promos.promos.get(&recommended_key).map(String::as_str);
    let latest = promos.promos.get(&latest_key).map(String::as_str);
    parse_maven_metadata(metadata_xml, game_version)
        .into_iter()
        .map(|(version, maven_version)| ForgeVersion {
            recommended: recommended == Some(version.as_str()),
            latest: latest == Some(version.as_str()),
            version,
            maven_version,
        })
        .collect()
}

pub fn resolve_version<'a>(
    versions: &'a [ForgeVersion],
    requested: Option<&str>,
    game_version: &str,
) -> Result<&'a ForgeVersion> {
    if versions.is_empty() {
        return Err(Error::LoaderUnavailable {
            loader: "forge",
            game_version: game_version.to_owned(),
        });
    }

    match requested {
        Some(wanted) => versions
            .iter()
            .find(|entry| entry.version == wanted || entry.maven_version == wanted)
            .ok_or_else(|| Error::NotFound {
                what: "forge version",
                name: wanted.to_owned(),
            }),
        None => versions
            .iter()
            .find(|entry| entry.recommended)
            .or_else(|| versions.iter().find(|entry| entry.latest))
            .or_else(|| versions.first())
            .ok_or_else(|| Error::LoaderUnavailable {
                loader: "forge",
                game_version: game_version.to_owned(),
            }),
    }
}

pub struct ForgeInstaller<'a> {
    client: &'a reqwest::Client,
    paths: &'a Paths,
    events: &'a EventSender,
    environment: Environment,
    endpoints: Endpoints,
}

impl<'a> ForgeInstaller<'a> {
    pub fn new(client: &'a reqwest::Client, paths: &'a Paths, events: &'a EventSender) -> Self {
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
            tokio::task::spawn_blocking(move || read_install_profile(&installer_bytes)).await??;
        match install_profile {
            InstallProfile::Legacy(legacy) => {
                self.install_legacy(&legacy, &installer_path, &profile_path)
                    .await
            }
            InstallProfile::Modern(modern) => {
                self.install_modern(
                    &modern,
                    game_version,
                    forge_version,
                    &installer_path,
                    &profile_path,
                    java_executable,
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
        if fs::metadata(installer_path).is_ok_and(|metadata| metadata.len() > 0) {
            return Ok(());
        }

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
        .await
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

        tokio::task::spawn_blocking(move || {
            let mut archive = open_zip(&installer_clone)?;
            extract_maven_entries(&mut archive, &paths)?;
            let coord = MavenCoordinate::parse(&install_coord)?;
            let target = paths.safe_library(&coord.path())?;
            let primary_entry = file_path.trim_start_matches('/');
            let fallback_entry = format!("maven/{}", coord.path());
            let jar_bytes = read_zip_entry(&mut archive, primary_entry)
                .or_else(|_| read_zip_entry(&mut archive, &fallback_entry))
                .map_err(|_| Error::ForgeInstaller {
                    detail: format!("missing bundled Forge jar {primary_entry}"),
                })?;
            write_file(&target, &jar_bytes)?;

            let raw_profile = read_zip_entry(&mut archive, "install_profile.json")?;
            let raw_value: serde_json::Value = serde_json::from_slice(&raw_profile)?;
            let version_info_value =
                raw_value
                    .get("versionInfo")
                    .ok_or_else(|| Error::ForgeInstaller {
                        detail: "missing versionInfo in legacy install_profile.json".to_owned(),
                    })?;
            write_file(
                &profile_clone,
                &serde_json::to_vec_pretty(version_info_value)?,
            )
        })
        .await??;

        install::install_libraries(
            self.client,
            self.paths,
            self.events,
            &self.environment,
            &legacy.version_info.libraries,
        )
        .await?;
        Ok(legacy.version_info.clone())
    }

    async fn install_modern(
        &self,
        modern: &ModernInstallProfile,
        game_version: &str,
        forge_version: &str,
        installer_path: &Path,
        profile_path: &Path,
        java_executable: &Path,
    ) -> Result<VersionProfile> {
        let json_entry = if modern.json.is_empty() {
            "version.json".to_owned()
        } else {
            modern.json.trim_start_matches('/').to_owned()
        };
        let installer_clone = installer_path.to_path_buf();
        let profile_clone = profile_path.to_path_buf();
        let paths = self.paths.clone();
        let version_profile = tokio::task::spawn_blocking(move || {
            let mut archive = open_zip(&installer_clone)?;
            let version_bytes = read_zip_entry(&mut archive, &json_entry)?;
            let version_profile: VersionProfile = serde_json::from_slice(&version_bytes)?;
            write_file(&profile_clone, &version_bytes)?;
            extract_maven_entries(&mut archive, &paths)?;
            Ok::<_, Error>(version_profile)
        })
        .await??;

        let mut all_libraries = modern.libraries.clone();
        all_libraries.extend(version_profile.libraries.iter().cloned());
        install::install_libraries(
            self.client,
            self.paths,
            self.events,
            &self.environment,
            &all_libraries,
        )
        .await?;

        let data_dir = self.paths.forge_data_dir(game_version, forge_version)?;
        let data = self
            .build_data_map(modern, game_version, installer_path, &data_dir)
            .await?;
        let client_processors: Vec<&Processor> = modern
            .processors
            .iter()
            .filter(|processor| {
                processor.sides.is_empty() || processor.sides.iter().any(|side| side == "client")
            })
            .collect();
        let marker = self.paths.forge_marker(game_version, forge_version)?;
        if is_modern_up_to_date(
            &client_processors,
            &version_profile.libraries,
            &data,
            self.paths,
            &marker,
        ) {
            return Ok(version_profile);
        }

        for processor in client_processors {
            self.run_processor(processor, &data, java_executable)
                .await?;
        }

        write_file(&marker, b"ok")?;
        Ok(version_profile)
    }

    async fn build_data_map(
        &self,
        modern: &ModernInstallProfile,
        game_version: &str,
        installer_path: &Path,
        data_dir: &Path,
    ) -> Result<HashMap<String, String>> {
        let mut data = HashMap::new();
        data.insert("SIDE".to_owned(), "client".to_owned());
        data.insert(
            "MINECRAFT_JAR".to_owned(),
            path_text(&self.paths.version_jar(game_version)),
        );
        data.insert("ROOT".to_owned(), path_text(self.paths.root()));
        data.insert("INSTALLER".to_owned(), path_text(installer_path));
        data.insert("LIBRARY_DIR".to_owned(), path_text(&self.paths.libraries()));

        let entries: Vec<(String, String)> = modern
            .data
            .iter()
            .map(|(key, value)| (key.clone(), value.client.clone()))
            .collect();
        let paths = self.paths.clone();
        let installer = installer_path.to_path_buf();
        let data_dir = data_dir.to_path_buf();
        let resolved = tokio::task::spawn_blocking(move || {
            let mut archive = open_zip(&installer)?;
            let mut resolved = Vec::with_capacity(entries.len());
            for (key, value) in entries {
                let mapped = if let Some(inner) = strip_wrapped(&value, '[', ']') {
                    path_text(&paths.safe_library(&MavenCoordinate::parse(inner)?.path())?)
                } else if let Some(literal) = strip_wrapped(&value, '\'', '\'') {
                    literal.to_owned()
                } else if let Some(entry_name) = value.strip_prefix('/') {
                    let target = paths::safe_join(&data_dir, entry_name)?;
                    let bytes = read_zip_entry(&mut archive, entry_name)?;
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

        for (key, value) in resolved {
            data.insert(key, value);
        }

        Ok(data)
    }

    async fn run_processor(
        &self,
        processor: &Processor,
        data: &HashMap<String, String>,
        java_executable: &Path,
    ) -> Result<()> {
        let outputs = resolve_outputs(processor, data, self.paths)?;
        if !outputs.is_empty() && all_outputs_match(&outputs) {
            return Ok(());
        }

        for (output_path, _) in &outputs {
            if let Some(parent) = output_path.parent() {
                fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
            }
        }

        let jar_coord = MavenCoordinate::parse(&processor.jar)?;
        let jar_path = self.paths.safe_library(&jar_coord.path())?;
        let jar_for_manifest = jar_path.clone();
        let main_class =
            tokio::task::spawn_blocking(move || read_main_class(&jar_for_manifest)).await??;

        let mut classpath = vec![path_text(&jar_path)];
        for dependency in &processor.classpath {
            let coord = MavenCoordinate::parse(dependency)?;
            classpath.push(path_text(&self.paths.safe_library(&coord.path())?));
        }

        let mut args = Vec::with_capacity(processor.args.len());
        for raw_arg in &processor.args {
            args.push(resolve_arg(raw_arg, data, self.paths)?);
        }

        let output = Command::new(java_executable)
            .arg("-cp")
            .arg(classpath.join(CLASSPATH_SEPARATOR))
            .arg(&main_class)
            .args(&args)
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
            return Err(Error::ForgeProcessor {
                processor: processor.jar.clone(),
                detail,
            });
        }

        for (output_path, expected_sha1) in outputs {
            if !file_matches_sha1(&output_path, &expected_sha1) {
                return Err(Error::HashMismatch { path: output_path });
            }
        }

        Ok(())
    }
}

fn read_install_profile(installer_path: &Path) -> Result<InstallProfile> {
    let mut archive = open_zip(installer_path)?;
    let bytes = read_zip_entry(&mut archive, "install_profile.json")?;
    Ok(serde_json::from_slice(&bytes)?)
}

fn open_zip(path: &Path) -> Result<ZipArchive<File>> {
    let file = File::open(path).map_err(|source| Error::io(path, source))?;
    ZipArchive::new(file).map_err(|source| Error::Zip {
        path: path.to_path_buf(),
        source,
    })
}

fn read_zip_entry(archive: &mut ZipArchive<File>, name: &str) -> Result<Vec<u8>> {
    let mut entry = archive.by_name(name).map_err(|_| Error::ForgeInstaller {
        detail: format!("missing entry {name}"),
    })?;
    let mut bytes = Vec::new();
    entry
        .read_to_end(&mut bytes)
        .map_err(|source| Error::io(name, source))?;
    Ok(bytes)
}

fn extract_maven_entries(archive: &mut ZipArchive<File>, paths: &Paths) -> Result<()> {
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: paths.libraries(),
            source,
        })?;
        if entry.is_dir() {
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
        let mut bytes = Vec::new();
        entry
            .read_to_end(&mut bytes)
            .map_err(|source| Error::io(&target, source))?;
        write_file(&target, &bytes)?;
    }

    Ok(())
}

fn read_main_class(jar_path: &Path) -> Result<String> {
    let mut archive = open_zip(jar_path)?;
    let manifest_bytes = read_zip_entry(&mut archive, "META-INF/MANIFEST.MF")?;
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
        .ok_or_else(|| Error::ForgeInstaller {
            detail: format!("missing Main-Class in {}", jar_path.display()),
        })
}

fn resolve_outputs(
    processor: &Processor,
    data: &HashMap<String, String>,
    paths: &Paths,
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
    paths: &Paths,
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

fn resolve_arg(raw: &str, data: &HashMap<String, String>, paths: &Paths) -> Result<String> {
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

    file::write(target, contents).map_err(|source| Error::io(target, source))
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn compare_versions(left: &str, right: &str) -> Ordering {
    let left_parts: Vec<u64> = left
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect();
    let right_parts: Vec<u64> = right
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect();
    left_parts.cmp(&right_parts).then_with(|| left.cmp(right))
}
