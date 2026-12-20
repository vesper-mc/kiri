use std::{cmp::Ordering, fs, io, time::Duration};

use kiri_net::cache;

use crate::{
    error::{Error, Result},
    paths::LoaderPaths,
};

const MAVEN_METADATA_URL: &str =
    "https://maven.neoforged.net/releases/net/neoforged/neoforge/maven-metadata.xml";
const MAVEN_BASE_URL: &str = "https://maven.neoforged.net/releases";
const CACHE_MAX_AGE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoints {
    pub maven_metadata: String,
    pub maven_base: String,
}

impl Endpoints {
    pub fn production() -> Self {
        Self {
            maven_metadata: MAVEN_METADATA_URL.to_owned(),
            maven_base: MAVEN_BASE_URL.to_owned(),
        }
    }

    pub fn under(base_url: &str) -> Self {
        let base = base_url.trim_end_matches('/');
        Self {
            maven_metadata: format!("{base}/maven-metadata.xml"),
            maven_base: base.to_owned(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NeoForgeVersion {
    pub version: String,
    pub stable: bool,
}

pub fn parse_maven_metadata(xml: &str, game_version: &str) -> Vec<String> {
    let Some(prefix) = version_prefix(game_version) else {
        return Vec::new();
    };
    let mut versions = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<version>") {
        let after_start = &rest[start + "<version>".len()..];
        let Some(end) = after_start.find("</version>") else {
            break;
        };
        let version = after_start[..end].trim();
        rest = &after_start[end + "</version>".len()..];
        if version.starts_with(&prefix) {
            versions.push(version.to_owned());
        }
    }

    versions.sort_by(|left, right| compare_versions(right, left));
    versions
}

pub async fn fetch_versions(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    game_version: &str,
) -> Result<Vec<NeoForgeVersion>> {
    fetch_versions_from(client, paths, &Endpoints::production(), game_version).await
}

pub async fn fetch_versions_from(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    endpoints: &Endpoints,
    game_version: &str,
) -> Result<Vec<NeoForgeVersion>> {
    let cache_file = paths.cache().join("neoforge_maven_metadata.xml");
    let metadata_xml = cache::load_or_fetch_with(
        client,
        &endpoints.maven_metadata,
        &cache_file,
        CACHE_MAX_AGE,
        |bytes| {
            String::from_utf8(bytes.to_vec()).map_err(|error| kiri_net::Error::Io {
                path: cache_file.clone(),
                source: io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("invalid UTF-8 in NeoForge maven metadata: {error}"),
                ),
            })
        },
    )
    .await?;

    Ok(neoforge_versions(&metadata_xml, game_version))
}

pub fn cached_versions(paths: &LoaderPaths, game_version: &str) -> Vec<NeoForgeVersion> {
    let Ok(metadata_xml) = fs::read_to_string(paths.cache().join("neoforge_maven_metadata.xml"))
    else {
        return Vec::new();
    };
    neoforge_versions(&metadata_xml, game_version)
}

fn neoforge_versions(metadata_xml: &str, game_version: &str) -> Vec<NeoForgeVersion> {
    parse_maven_metadata(metadata_xml, game_version)
        .into_iter()
        .map(|version| {
            let stable = !version.contains('-');
            NeoForgeVersion { version, stable }
        })
        .collect()
}

pub fn resolve_version<'a>(
    versions: &'a [NeoForgeVersion],
    requested: Option<&str>,
    game_version: &str,
) -> Result<&'a NeoForgeVersion> {
    if versions.is_empty() {
        return Err(Error::LoaderUnavailable {
            loader: "neoforge",
            game_version: game_version.to_owned(),
        });
    }

    match requested {
        Some(wanted) => versions
            .iter()
            .find(|entry| entry.version == wanted)
            .ok_or_else(|| Error::NotFound {
                what: "neoforge version",
                name: wanted.to_owned(),
            }),
        None => versions
            .iter()
            .find(|entry| entry.stable)
            .or_else(|| versions.first())
            .ok_or_else(|| Error::LoaderUnavailable {
                loader: "neoforge",
                game_version: game_version.to_owned(),
            }),
    }
}

fn version_prefix(game_version: &str) -> Option<String> {
    let parts: Vec<&str> = game_version.split('.').collect();
    if parts
        .iter()
        .any(|part| part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()))
    {
        return None;
    }

    match parts.as_slice() {
        ["1", minor] => Some(format!("{minor}.0.")),
        ["1", minor, patch] => Some(format!("{minor}.{patch}.")),
        [year, drop] => Some(format!("{year}.{drop}.0.")),
        [year, drop, hotfix] => Some(format!("{year}.{drop}.{hotfix}.")),
        _ => None,
    }
}

fn compare_versions(left: &str, right: &str) -> Ordering {
    let (left_core, left_suffix) = split_suffix(left);
    let (right_core, right_suffix) = split_suffix(right);
    let left_parts: Vec<u64> = left_core
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect();
    let right_parts: Vec<u64> = right_core
        .split('.')
        .filter_map(|part| part.parse::<u64>().ok())
        .collect();
    left_parts
        .cmp(&right_parts)
        .then_with(|| match (left_suffix, right_suffix) {
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => a.cmp(b),
            (None, None) => Ordering::Equal,
        })
}

fn split_suffix(version: &str) -> (&str, Option<&str>) {
    match version.split_once('-') {
        Some((core, suffix)) => (core, Some(suffix)),
        None => (version, None),
    }
}
