use std::{
    borrow::Cow,
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

use kiri_meta::{
    loader::LoaderKind,
    paper::Build,
    profile::{ServerLaunchSpec, ServerProfile, VerifiedFile},
};
use kiri_net::{
    cache,
    download::{CheckedDownload, Checksum, download_file_checked, file_matches_sha256},
    event::EventSender,
};
use reqwest::StatusCode;
use zip::ZipArchive;

use crate::{
    error::{Error, Result},
    paths::LoaderPaths,
    relative_path,
};

const API_URL: &str = "https://fill.papermc.io";
const CACHE_MAX_AGE: Duration = Duration::from_secs(10 * 60);
const DEFAULT_DOWNLOAD_KEY: &str = "server:default";
const DOWNLOAD_CONTEXT_ENTRY: &str = "META-INF/download-context";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaperVersion {
    pub version: String,
    pub build: u64,
    pub stable: bool,
    pub url: String,
    pub sha256: Option<String>,
    pub size: Option<u64>,
}

pub async fn fetch_versions(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    game_version: &str,
) -> Result<Vec<PaperVersion>> {
    fetch_versions_from(client, paths, API_URL, game_version).await
}

pub async fn fetch_versions_from(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    api_url: &str,
    game_version: &str,
) -> Result<Vec<PaperVersion>> {
    let safe_version = kiri_fs::safe_segment(game_version)?;
    let url = format!(
        "{}/v3/projects/paper/versions/{safe_version}/builds",
        api_url.trim_end_matches('/')
    );
    let builds: Vec<Build> = match cache::load_or_fetch(
        client,
        &url,
        &builds_cache_file(paths, safe_version),
        CACHE_MAX_AGE,
    )
    .await
    {
        Ok(builds) => builds,
        Err(kiri_net::Error::Http { source, .. })
            if source.status() == Some(StatusCode::NOT_FOUND) =>
        {
            return Ok(Vec::new());
        }
        Err(error) => return Err(error.into()),
    };
    Ok(paper_versions(builds))
}

pub fn cached_versions(paths: &LoaderPaths, game_version: &str) -> Vec<PaperVersion> {
    kiri_fs::safe_segment(game_version)
        .ok()
        .and_then(|safe_version| fs::read(builds_cache_file(paths, safe_version)).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .map(paper_versions)
        .unwrap_or_default()
}

fn builds_cache_file(paths: &LoaderPaths, safe_version: &str) -> PathBuf {
    paths
        .cache()
        .join(format!("paper_builds_{safe_version}.json"))
}

fn paper_versions(builds: Vec<Build>) -> Vec<PaperVersion> {
    let mut versions: Vec<PaperVersion> = builds
        .into_iter()
        .filter_map(|mut build| {
            let download = build.downloads.remove(DEFAULT_DOWNLOAD_KEY)?;
            let stable = matches!(
                build.channel.to_ascii_uppercase().as_str(),
                "STABLE" | "RECOMMENDED"
            );
            Some(PaperVersion {
                version: build.id.to_string(),
                build: build.id,
                stable,
                url: download.url,
                sha256: download.checksums.sha256,
                size: download.size,
            })
        })
        .collect();
    versions.sort_by_key(|entry| std::cmp::Reverse(entry.build));
    versions
}

pub fn resolve_version<'a>(
    versions: &'a [PaperVersion],
    requested: Option<&str>,
    game_version: &str,
) -> Result<&'a PaperVersion> {
    if versions.is_empty() {
        return Err(Error::LoaderUnavailable {
            loader: "paper",
            game_version: game_version.to_owned(),
        });
    }

    match requested {
        Some(wanted) => versions
            .iter()
            .find(|entry| entry.version == wanted)
            .ok_or_else(|| Error::NotFound {
                what: "paper build",
                name: wanted.to_owned(),
            }),
        None => versions
            .iter()
            .find(|entry| entry.stable)
            .or_else(|| versions.first())
            .ok_or_else(|| Error::LoaderUnavailable {
                loader: "paper",
                game_version: game_version.to_owned(),
            }),
    }
}

pub struct PaperInstaller<'a> {
    client: &'a reqwest::Client,
    paths: &'a LoaderPaths,
    events: &'a EventSender,
    api_url: &'a str,
}

impl<'a> PaperInstaller<'a> {
    pub fn new(
        client: &'a reqwest::Client,
        paths: &'a LoaderPaths,
        events: &'a EventSender,
    ) -> Self {
        Self {
            client,
            paths,
            events,
            api_url: API_URL,
        }
    }

    pub fn with_api_url(self, api_url: &'a str) -> Self {
        Self { api_url, ..self }
    }

    pub async fn install(&self, game_version: &str, build_version: &str) -> Result<ServerProfile> {
        let versions =
            fetch_versions_from(self.client, self.paths, self.api_url, game_version).await?;
        let resolved = resolve_version(&versions, Some(build_version), game_version)?;
        let jar_path = self.paths.paper_jar(game_version, &resolved.version)?;
        let bundle_dir = self.paths.paper_bundle(game_version, &resolved.version)?;
        let profile_path =
            self.paths
                .server_profile(LoaderKind::Paper, game_version, &resolved.version)?;

        let download = CheckedDownload {
            url: Cow::Borrowed(&resolved.url),
            path: jar_path.clone(),
            checksum: resolved.sha256.as_deref().map(Checksum::Sha256),
            size: resolved.size,
        };
        download_file_checked(self.client, &download, self.events).await?;

        let paths = self.paths.clone();
        let game = game_version.to_owned();
        let jar_for_seed = jar_path.clone();
        let bundle_for_seed = bundle_dir.clone();
        let _ = tokio::task::spawn_blocking(move || {
            seed_vanilla_cache(&paths, &game, &jar_for_seed, &bundle_for_seed);
        })
        .await;

        let jar_rel = relative_path(self.paths.root(), &jar_path)?;
        let bundle_rel = relative_path(self.paths.root(), &bundle_dir)?;
        let profile = ServerProfile {
            id: format!("paper-{game_version}-{}", resolved.version),
            java_version: None,
            launch: ServerLaunchSpec::BundledJar {
                jar: jar_rel.clone(),
                bundle_dir: bundle_rel,
            },
            files: vec![VerifiedFile {
                path: jar_rel,
                sha1: None,
                sha256: resolved.sha256.clone(),
                size: resolved.size,
            }],
        };
        let bytes = serde_json::to_vec_pretty(&profile)?;
        let profile_clone = profile_path.clone();
        tokio::task::spawn_blocking(move || {
            if let Some(parent) = profile_clone.parent() {
                fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
            }

            kiri_fs::write(&profile_clone, &bytes)
                .map_err(|source| Error::io(&profile_clone, source))
        })
        .await??;
        Ok(profile)
    }
}

/// Best-effort seeding of Paperclip 3's vanilla cache from Kiri's shared server jar.
pub fn seed_vanilla_cache(
    paths: &LoaderPaths,
    game_version: &str,
    paper_jar: &Path,
    bundle_dir: &Path,
) {
    let source = paths.server_jar(game_version);
    if !source.is_file() {
        return;
    }

    let Ok(file) = File::open(paper_jar) else {
        return;
    };
    let Ok(mut archive) = ZipArchive::new(file) else {
        return;
    };
    let Ok(mut entry) = archive.by_name(DOWNLOAD_CONTEXT_ENTRY) else {
        return;
    };
    let mut contents = String::new();
    if entry.read_to_string(&mut contents).is_err() {
        return;
    }

    let Some(line) = contents.lines().find(|line| !line.trim().is_empty()) else {
        return;
    };
    let mut parts = line.split('\t');
    let (Some(sha256), Some(_url), Some(filename), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return;
    };
    let sha256 = sha256.trim();
    let filename = filename.trim();
    let Ok(filename) = kiri_fs::safe_segment(filename) else {
        return;
    };
    if !file_matches_sha256(&source, sha256) {
        return;
    }

    let target = bundle_dir.join("cache").join(filename);
    if file_matches_sha256(&target, sha256) {
        return;
    }

    if let Some(parent) = target.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return;
    }

    let _ = kiri_fs::link_or_copy(&source, &target);
}
