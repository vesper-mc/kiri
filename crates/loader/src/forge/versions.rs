use std::{cmp::Ordering, fs, time::Duration};

use kiri_meta::forge::Promotions;
use kiri_net::cache;

use crate::{
    error::{Error, Result},
    paths::LoaderPaths,
};

const PROMOTIONS_URL: &str =
    "https://files.minecraftforge.net/net/minecraftforge/forge/promotions_slim.json";
const MAVEN_METADATA_URL: &str =
    "https://maven.minecraftforge.net/net/minecraftforge/forge/maven-metadata.xml";
const MAVEN_BASE_URL: &str = "https://maven.minecraftforge.net";
const CACHE_MAX_AGE: Duration = Duration::from_secs(10 * 60);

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
    paths: &LoaderPaths,
    game_version: &str,
) -> Result<Vec<ForgeVersion>> {
    fetch_versions_from(client, paths, &Endpoints::production(), game_version).await
}

pub async fn fetch_versions_from(
    client: &reqwest::Client,
    paths: &LoaderPaths,
    endpoints: &Endpoints,
    game_version: &str,
) -> Result<Vec<ForgeVersion>> {
    let metadata_xml = cache::load_or_fetch_with(
        client,
        &endpoints.maven_metadata,
        &paths.cache().join("forge_maven_metadata.xml"),
        CACHE_MAX_AGE,
        |bytes| {
            String::from_utf8(bytes.to_vec()).map_err(|error| kiri_net::Error::Io {
                path: paths.cache().join("forge_maven_metadata.xml"),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("invalid UTF-8 in Forge maven metadata: {error}"),
                ),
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

pub fn cached_versions(paths: &LoaderPaths, game_version: &str) -> Vec<ForgeVersion> {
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
