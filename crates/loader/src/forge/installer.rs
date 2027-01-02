use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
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
    profile::{ServerLaunchSpec, ServerProfile, VerifiedFile, VersionProfile},
    rules::Environment,
    side::Side,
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
    install_libraries, install_libraries_for_side,
    paths::LoaderPaths,
    relative_path,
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

pub(crate) struct ModernServerInstallTarget<'a> {
    pub loader: &'static str,
    pub game_version: &'a str,
    pub default_server_dir: Option<String>,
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

    pub async fn install_server(
        &self,
        game_version: &str,
        forge_version: &str,
        java_executable: &Path,
    ) -> Result<ServerProfile> {
        let installer_path = self.paths.forge_installer(game_version, forge_version)?;
        let profile_path =
            self.paths
                .server_profile(LoaderKind::Forge, game_version, forge_version)?;
        self.ensure_installer_jar(game_version, forge_version, &installer_path)
            .await?;

        let installer_bytes = installer_path.clone();
        let install_profile =
            tokio::task::spawn_blocking(move || read_install_profile(&installer_bytes, "Forge"))
                .await??;
        match install_profile {
            InstallProfile::Legacy(legacy) => {
                self.install_legacy_server(&legacy, &installer_path, &profile_path)
                    .await
            }
            InstallProfile::Modern(modern) => {
                let data_dir = self.paths.forge_data_dir(game_version, forge_version)?;
                let marker_path = self
                    .paths
                    .forge_server_marker(game_version, forge_version)?;
                let maven_version = if forge_version.starts_with(&format!("{game_version}-")) {
                    forge_version.to_owned()
                } else {
                    format!("{game_version}-{forge_version}")
                };
                install_modern_server(
                    self.client,
                    self.paths,
                    self.events,
                    &self.environment,
                    &modern,
                    ModernServerInstallTarget {
                        loader: "Forge",
                        game_version,
                        default_server_dir: Some(format!(
                            "net/minecraftforge/forge/{maven_version}"
                        )),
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

    async fn install_legacy_server(
        &self,
        legacy: &LegacyInstallProfile,
        installer_path: &Path,
        profile_path: &Path,
    ) -> Result<ServerProfile> {
        let installer_clone = installer_path.to_path_buf();
        let paths = self.paths.clone();
        let file_path = legacy.install.file_path.clone();
        let install_coord = legacy.install.path.clone();

        let cancelled = Arc::new(AtomicBool::new(false));
        let guard = DropGuard::new(Arc::clone(&cancelled), |flag| {
            flag.store(true, Ordering::Relaxed);
        });
        let (universal_rel, universal_path) = tokio::task::spawn_blocking(move || {
            let mut archive = open_zip(&installer_clone)?;
            extract_maven_entries(&mut archive, &paths, &cancelled)?;
            let coord = MavenCoordinate::parse(&install_coord)?;
            let rel = coord.path();
            let target = paths.safe_library(&rel)?;
            let primary_entry = file_path.trim_start_matches('/');
            let fallback_entry = format!("maven/{rel}");
            let jar_bytes = read_zip_entry(&mut archive, primary_entry, "Forge")
                .or_else(|_| read_zip_entry(&mut archive, &fallback_entry, "Forge"))
                .map_err(|_| Error::Installer {
                    loader: "Forge",
                    detail: format!("missing bundled Forge jar {primary_entry}"),
                })?;
            write_file(&target, &jar_bytes)?;
            Ok::<_, Error>((rel, target))
        })
        .await??;
        DropGuard::dismiss(guard);

        install_libraries_for_side(
            self.client,
            self.paths,
            self.events,
            &self.environment,
            &legacy.version_info.libraries,
            Side::Server,
        )
        .await?;

        let jar_for_manifest = universal_path.clone();
        let (main_class, class_path) =
            tokio::task::spawn_blocking(move || read_manifest(&jar_for_manifest, "Forge"))
                .await??;
        let launch = resolve_classpath_spec(
            &universal_rel,
            main_class,
            class_path.as_deref(),
            &legacy.version_info.libraries,
            &self.environment,
            self.paths,
            true,
        )?;
        let files = collect_server_files(
            self.paths,
            &self.environment,
            &[],
            &legacy.version_info.libraries,
            None,
            &launch,
        )?;
        let profile = ServerProfile {
            id: legacy.version_info.id.clone(),
            java_version: legacy.version_info.java_version.clone(),
            launch,
            files,
        };
        write_server_profile(profile_path, &profile).await?;
        Ok(profile)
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

    let minecraft_jar = paths.version_jar(target.game_version);
    let data = build_data_map(
        paths,
        modern,
        ProcessorInputs {
            game_version: target.game_version,
            installer_path: target.installer_path,
            data_dir: target.data_dir,
            loader,
            side: Side::Client,
            minecraft_jar: &minecraft_jar,
        },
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

pub(crate) async fn install_modern_server(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    events: &EventSender,
    environment: &Environment<'_>,
    modern: &ModernInstallProfile,
    target: ModernServerInstallTarget<'_>,
) -> Result<ServerProfile> {
    let json_entry = if modern.json.is_empty() {
        "version.json".to_owned()
    } else {
        modern.json.trim_start_matches('/').to_owned()
    };
    let installer_clone = target.installer_path.to_path_buf();
    let paths_clone = paths.clone();
    let loader = target.loader;
    let cancelled = Arc::new(AtomicBool::new(false));
    let guard = DropGuard::new(Arc::clone(&cancelled), |flag| {
        flag.store(true, Ordering::Relaxed);
    });
    let (version_profile, extracted) = tokio::task::spawn_blocking(move || {
        let mut archive = open_zip(&installer_clone)?;
        let version_bytes = read_zip_entry(&mut archive, &json_entry, loader)?;
        let version_profile: VersionProfile = serde_json::from_slice(&version_bytes)?;
        let extracted = extract_maven_entries(&mut archive, &paths_clone, &cancelled)?;
        Ok::<_, Error>((version_profile, extracted))
    })
    .await??;
    DropGuard::dismiss(guard);

    let mut all_libraries = modern.libraries.clone();
    all_libraries.extend(version_profile.libraries.iter().cloned());
    install_libraries_for_side(
        client,
        paths,
        events,
        environment,
        &all_libraries,
        Side::Server,
    )
    .await?;

    let source_server_jar = paths.server_jar(target.game_version);
    let staged_jar = match modern.server_jar_path.as_deref() {
        Some(template) => {
            let staged = resolve_server_jar_path(paths, template, target.game_version, loader)?;
            let src = source_server_jar.clone();
            let dst = staged.clone();
            tokio::task::spawn_blocking(move || stage_server_jar(&src, &dst)).await??;
            Some(staged)
        }
        None => None,
    };
    let minecraft_jar = staged_jar.as_deref().unwrap_or(&source_server_jar);

    let data = build_data_map(
        paths,
        modern,
        ProcessorInputs {
            game_version: target.game_version,
            installer_path: target.installer_path,
            data_dir: target.data_dir,
            loader,
            side: Side::Server,
            minecraft_jar,
        },
    )
    .await?;
    let server_processors: Vec<&Processor> = modern
        .processors
        .iter()
        .filter(|processor| {
            processor.sides.is_empty() || processor.sides.iter().any(|side| side == "server")
        })
        .collect();
    if !is_modern_server_up_to_date(&server_processors, &data, paths, target.marker_path) {
        for processor in &server_processors {
            run_processor(paths, processor, &data, target.java_executable, loader).await?;
        }

        write_file(target.marker_path, b"ok")?;
    }

    let launch = detect_server_launch(
        paths,
        environment,
        modern,
        &version_profile,
        &extracted,
        target.default_server_dir.as_deref(),
        loader,
    )
    .await?;
    let mut processor_outputs = Vec::new();
    for processor in &server_processors {
        processor_outputs.extend(resolve_outputs(processor, &data, paths)?);
    }

    let files = collect_server_files(
        paths,
        environment,
        &processor_outputs,
        &all_libraries,
        staged_jar.as_deref(),
        &launch,
    )?;
    let profile = ServerProfile {
        id: version_profile.id,
        java_version: version_profile.java_version,
        launch,
        files,
    };
    write_server_profile(target.profile_path, &profile).await?;
    Ok(profile)
}

async fn detect_server_launch(
    paths: &LoaderPaths,
    environment: &Environment<'_>,
    modern: &ModernInstallProfile,
    version_profile: &VersionProfile,
    extracted: &[String],
    default_server_dir: Option<&str>,
    loader: &'static str,
) -> Result<ServerLaunchSpec> {
    let modern_coord = modern
        .path
        .as_deref()
        .and_then(|raw| MavenCoordinate::parse(raw).ok());

    if let Some(coord) = &modern_coord {
        let rel = coord.path();
        if (coord.classifier == Some("shim") || rel.ends_with("-shim.jar"))
            && paths.safe_library(&rel)?.is_file()
        {
            return Ok(ServerLaunchSpec::ShimJar { library: rel });
        }
    }

    if let Some(shim) = extracted.iter().find(|entry| {
        entry.starts_with("net/minecraftforge/forge/") && entry.ends_with("-shim.jar")
    }) && paths.safe_library(shim)?.is_file()
    {
        return Ok(ServerLaunchSpec::ShimJar {
            library: shim.clone(),
        });
    }

    let mut fallback_dirs = Vec::new();
    if let Some(coord) = &modern_coord
        && let Some((parent, _)) = coord.path().rsplit_once('/')
    {
        fallback_dirs.push(parent.to_owned());
    }

    if let Some(dir) = default_server_dir {
        fallback_dirs.push(dir.to_owned());
    }

    let find_args = |filename: &str| -> Result<Option<String>> {
        if let Some(entry) = extracted
            .iter()
            .find(|entry| entry == &filename || entry.ends_with(&format!("/{filename}")))
            && paths.safe_library(entry)?.is_file()
        {
            return Ok(Some(entry.clone()));
        }

        for dir in &fallback_dirs {
            let candidate = format!("{dir}/{filename}");
            if paths.safe_library(&candidate)?.is_file() {
                return Ok(Some(candidate));
            }
        }

        Ok(None)
    };
    let unix = find_args("unix_args.txt")?;
    let windows = find_args("win_args.txt")?;
    if unix.is_some() || windows.is_some() {
        return Ok(ServerLaunchSpec::ArgsFile { unix, windows });
    }

    if let Some(coord) = &modern_coord {
        let rel = coord.path();
        let jar_path = paths.safe_library(&rel)?;
        if jar_path.is_file() {
            let jar_for_manifest = jar_path.clone();
            let (main_class, class_path) =
                tokio::task::spawn_blocking(move || read_manifest(&jar_for_manifest, loader))
                    .await??;
            return resolve_classpath_spec(
                &rel,
                main_class,
                class_path.as_deref(),
                &version_profile.libraries,
                environment,
                paths,
                false,
            );
        }
    }

    Err(Error::Installer {
        loader,
        detail: "could not determine how to launch server".to_owned(),
    })
}

fn resolve_server_jar_path(
    paths: &LoaderPaths,
    template: &str,
    game_version: &str,
    loader: &'static str,
) -> Result<PathBuf> {
    let expanded = template.replace("{MINECRAFT_VERSION}", game_version);
    if let Some(rest) = expanded.strip_prefix("{LIBRARY_DIR}/") {
        paths.safe_library(rest)
    } else if let Some(rest) = expanded.strip_prefix("{ROOT}/") {
        Ok(kiri_fs::safe_join(paths.root(), rest)?)
    } else {
        Err(Error::Installer {
            loader,
            detail: format!("unsupported serverJarPath template: {template}"),
        })
    }
}

fn stage_server_jar(source: &Path, target: &Path) -> Result<()> {
    if source == target || !source.is_file() {
        return Ok(());
    }

    if target.is_file() && files_equal(source, target) {
        return Ok(());
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
    }

    kiri_fs::link_or_copy(source, target).map_err(|source| Error::io(target, source))
}

fn files_equal(left: &Path, right: &Path) -> bool {
    let (Ok(left_meta), Ok(right_meta)) = (fs::metadata(left), fs::metadata(right)) else {
        return false;
    };
    if !left_meta.is_file() || !right_meta.is_file() || left_meta.len() != right_meta.len() {
        return false;
    }

    let (Ok(mut left_file), Ok(mut right_file)) = (File::open(left), File::open(right)) else {
        return false;
    };
    let mut left_buf = [0_u8; 8192];
    let mut right_buf = [0_u8; 8192];
    loop {
        let Ok(n) = left_file.read(&mut left_buf) else {
            return false;
        };
        if n == 0 {
            return true;
        }

        if right_file.read_exact(&mut right_buf[..n]).is_err() || left_buf[..n] != right_buf[..n] {
            return false;
        }
    }
}

fn resolve_classpath_spec(
    main_jar_rel: &str,
    main_class: String,
    class_path: Option<&str>,
    extra_libraries: &[Library],
    environment: &Environment<'_>,
    paths: &LoaderPaths,
    force_include_server_jar: bool,
) -> Result<ServerLaunchSpec> {
    let mut libs = vec![main_jar_rel.to_owned()];
    let mut seen: HashSet<String> = libs.iter().cloned().collect();
    let mut include_server_jar = force_include_server_jar;

    if let Some(class_path) = class_path {
        for entry in class_path.split_whitespace() {
            if let Some(rest) = entry
                .strip_prefix("libraries/")
                .or_else(|| entry.strip_prefix("libraries\\"))
            {
                let normalized = rest.replace('\\', "/");
                paths.safe_library(&normalized)?;
                if seen.insert(normalized.clone()) {
                    libs.push(normalized);
                }
            } else if entry.starts_with("minecraft_server")
                || entry.ends_with("-server.jar")
                || entry == "server.jar"
            {
                include_server_jar = true;
            }
        }
    }

    for library_path in libraries::classpath_for_side(
        extra_libraries,
        environment,
        &paths.libraries(),
        Side::Server,
    ) {
        let rel = relative_path(&paths.libraries(), &library_path)?;
        if seen.insert(rel.clone()) {
            libs.push(rel);
        }
    }

    Ok(ServerLaunchSpec::Classpath {
        main_class,
        libraries: libs,
        include_server_jar,
    })
}

fn collect_server_files(
    paths: &LoaderPaths,
    environment: &Environment<'_>,
    processor_outputs: &[(PathBuf, String)],
    libraries: &[Library],
    staged_jar: Option<&Path>,
    launch: &ServerLaunchSpec,
) -> Result<Vec<VerifiedFile>> {
    let mut by_path: HashMap<String, VerifiedFile> = HashMap::new();
    let mut insert = |mut entry: VerifiedFile| {
        if let Some(existing) = by_path.get_mut(&entry.path) {
            if existing.sha256.is_none() {
                existing.sha256 = entry.sha256.take();
            }

            if existing.sha1.is_none() {
                existing.sha1 = entry.sha1.take();
            }

            if existing.size.is_none() {
                existing.size = entry.size.take();
            }
        } else {
            by_path.insert(entry.path.clone(), entry);
        }
    };

    for (path, sha1) in processor_outputs {
        if let Ok(rel) = relative_path(paths.root(), path) {
            insert(VerifiedFile {
                path: rel,
                sha1: (!sha1.is_empty()).then(|| sha1.clone()),
                sha256: None,
                size: fs::metadata(path).ok().map(|meta| meta.len()),
            });
        }
    }

    for download in libraries::resolve_downloads_for_side(
        libraries,
        environment,
        &paths.libraries(),
        Side::Server,
    )? {
        if !download.url.is_empty()
            && let Ok(rel) = relative_path(paths.root(), &download.path)
        {
            insert(VerifiedFile {
                path: rel,
                sha1: download.sha1.map(str::to_owned),
                sha256: None,
                size: download.size,
            });
        }
    }

    if let Some(staged) = staged_jar
        && staged.is_file()
        && let Ok(rel) = relative_path(paths.root(), staged)
    {
        insert(VerifiedFile {
            path: rel,
            sha1: None,
            sha256: None,
            size: fs::metadata(staged).ok().map(|meta| meta.len()),
        });
    }

    let mut add_library_file = |lib_rel: &str| -> Result<()> {
        let full = paths.safe_library(lib_rel)?;
        if let Ok(rel) = relative_path(paths.root(), &full) {
            insert(VerifiedFile {
                path: rel,
                sha1: None,
                sha256: None,
                size: fs::metadata(&full).ok().map(|meta| meta.len()),
            });
        }
        Ok(())
    };
    match launch {
        ServerLaunchSpec::BundledJar { jar, .. } => {
            insert(VerifiedFile {
                path: jar.clone(),
                sha1: None,
                sha256: None,
                size: None,
            });
        }
        ServerLaunchSpec::ShimJar { library } => add_library_file(library)?,
        ServerLaunchSpec::ArgsFile { unix, windows } => {
            if let Some(unix) = unix {
                add_library_file(unix)?;
            }

            if let Some(windows) = windows {
                add_library_file(windows)?;
            }
        }
        ServerLaunchSpec::Classpath { libraries, .. } => {
            for library in libraries {
                add_library_file(library)?;
            }
        }
    }

    let mut files: Vec<VerifiedFile> = by_path.into_values().collect();
    files.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(files)
}

async fn write_server_profile(profile_path: &Path, profile: &ServerProfile) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(profile)?;
    let path = profile_path.to_path_buf();
    tokio::task::spawn_blocking(move || write_file(&path, &bytes)).await?
}

struct ProcessorInputs<'a> {
    game_version: &'a str,
    installer_path: &'a Path,
    data_dir: &'a Path,
    loader: &'static str,
    side: Side,
    minecraft_jar: &'a Path,
}

async fn build_data_map(
    paths: &LoaderPaths,
    modern: &ModernInstallProfile,
    inputs: ProcessorInputs<'_>,
) -> Result<HashMap<String, String>> {
    let ProcessorInputs {
        game_version,
        installer_path,
        data_dir,
        loader,
        side,
        minecraft_jar,
    } = inputs;
    let side_name = match side {
        Side::Client => "client",
        Side::Server => "server",
    };
    let mut data = HashMap::new();
    data.insert("SIDE".to_owned(), side_name.to_owned());
    data.insert("MINECRAFT_JAR".to_owned(), path_text(minecraft_jar));
    data.insert("MINECRAFT_VERSION".to_owned(), game_version.to_owned());
    data.insert("ROOT".to_owned(), path_text(paths.root()));
    data.insert("INSTALLER".to_owned(), path_text(installer_path));
    data.insert("LIBRARY_DIR".to_owned(), path_text(&paths.libraries()));

    let entries: Vec<(String, String)> = modern
        .data
        .iter()
        .map(|(key, value)| {
            let side_value = match side {
                Side::Client => &value.client,
                Side::Server => &value.server,
            };
            (key.clone(), side_value.clone())
        })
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

            let mapped = if value.is_empty() {
                String::new()
            } else if let Some(inner) = strip_wrapped(&value, '[', ']') {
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
) -> Result<Vec<String>> {
    let mut extracted = Vec::new();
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
        extracted.push(relative);
    }

    Ok(extracted)
}

fn read_manifest(jar_path: &Path, loader: &'static str) -> Result<(String, Option<String>)> {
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

    let find_header = |prefix: &str| {
        unfolded
            .iter()
            .find_map(|line| {
                line.strip_prefix(prefix)
                    .map(|value| value.trim().to_owned())
            })
            .filter(|value| !value.is_empty())
    };
    let main_class = find_header("Main-Class:").ok_or_else(|| Error::Installer {
        loader,
        detail: format!("missing Main-Class in {}", jar_path.display()),
    })?;
    let class_path = find_header("Class-Path:");
    Ok((main_class, class_path))
}

fn read_main_class(jar_path: &Path, loader: &'static str) -> Result<String> {
    read_manifest(jar_path, loader).map(|(main_class, _)| main_class)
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

fn is_modern_server_up_to_date(
    server_processors: &[&Processor],
    data: &HashMap<String, String>,
    paths: &LoaderPaths,
    marker: &Path,
) -> bool {
    let mut checked_any = false;
    for processor in server_processors {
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

    if checked_any {
        true
    } else {
        server_processors.is_empty() || marker.is_file()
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
