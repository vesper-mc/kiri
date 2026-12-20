use std::{collections::BTreeMap, error, fmt};

use serde::{Deserialize, Serialize};

use crate::loader::Loader;

pub const FORMAT_VERSION: u32 = 1;
pub const GAME_MINECRAFT: &str = "minecraft";
pub const INDEX_FILENAME: &str = "modrinth.index.json";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrpackIndex {
    pub format_version: u32,
    pub game: String,
    pub version_id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub files: Vec<MrpackFile>,
    pub dependencies: BTreeMap<String, String>,
}

impl MrpackIndex {
    pub fn minecraft_version(&self) -> Option<&str> {
        self.dependencies.get(GAME_MINECRAFT).map(String::as_str)
    }

    pub fn loader(&self) -> Result<Option<Loader>, MrpackDependencyError> {
        let candidates = [
            ("fabric-loader", Loader::fabric as fn(String) -> Loader),
            ("forge", Loader::forge),
            ("quilt-loader", Loader::quilt),
            ("neoforge", Loader::neoforge),
        ];
        let mut found = None;
        for (key, build) in candidates {
            if let Some(version) = self.dependencies.get(key) {
                if found.is_some() {
                    return Err(MrpackDependencyError::MultipleLoaders);
                }

                found = Some(build(version.clone()));
            }
        }

        Ok(found)
    }

    pub fn dependencies_for(mc_version: &str, loader: Option<&Loader>) -> BTreeMap<String, String> {
        let mut dependencies = BTreeMap::new();
        dependencies.insert(GAME_MINECRAFT.to_owned(), mc_version.to_owned());
        if let Some(loader) = loader {
            let key = match loader.kind {
                crate::loader::LoaderKind::Fabric => "fabric-loader",
                crate::loader::LoaderKind::Forge => "forge",
                crate::loader::LoaderKind::Quilt => "quilt-loader",
                crate::loader::LoaderKind::NeoForge => "neoforge",
            };
            dependencies.insert(key.to_owned(), loader.version.clone());
        }

        dependencies
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MrpackFile {
    pub path: String,
    pub hashes: MrpackHashes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<MrpackEnv>,
    pub downloads: Vec<String>,
    pub file_size: u64,
}

impl MrpackFile {
    pub fn is_client_included(&self) -> bool {
        self.env
            .as_ref()
            .is_none_or(|env| env.client != EnvSupport::Unsupported)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MrpackHashes {
    pub sha1: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha512: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MrpackEnv {
    pub client: EnvSupport,
    pub server: EnvSupport,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EnvSupport {
    Required,
    Optional,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MrpackDependencyError {
    MissingMinecraft,
    MultipleLoaders,
}

impl fmt::Display for MrpackDependencyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingMinecraft => f.write_str("missing minecraft dependency"),
            Self::MultipleLoaders => f.write_str("multiple mod loaders declared in dependencies"),
        }
    }
}

impl error::Error for MrpackDependencyError {}

pub fn sanitize_instance_name(name: &str) -> String {
    let mut result = String::with_capacity(name.len());
    let mut previous_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' {
            result.push(ch);
            previous_dash = false;
        } else if !previous_dash {
            result.push('-');
            previous_dash = true;
        }
    }

    let trimmed = result.trim_start_matches(['.', '-']).trim_end_matches('-');
    if trimmed.is_empty() {
        "modpack".to_owned()
    } else {
        trimmed.to_owned()
    }
}
