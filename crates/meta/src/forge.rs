use std::collections::HashMap;

use serde::Deserialize;

use crate::{profile::VersionProfile, version::Library};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Promotions {
    #[serde(default)]
    pub promos: HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum InstallProfile {
    Legacy(Box<LegacyInstallProfile>),
    Modern(Box<ModernInstallProfile>),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyInstallProfile {
    pub install: LegacyInstall,
    pub version_info: VersionProfile,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyInstall {
    pub path: String,
    pub file_path: String,
    pub minecraft: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModernInstallProfile {
    #[serde(default)]
    pub spec: u32,
    pub version: String,
    pub minecraft: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub server_jar_path: Option<String>,
    #[serde(default)]
    pub json: String,
    #[serde(default)]
    pub data: HashMap<String, SidedValue>,
    #[serde(default)]
    pub processors: Vec<Processor>,
    #[serde(default)]
    pub libraries: Vec<Library>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SidedValue {
    pub client: String,
    #[serde(default)]
    pub server: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Processor {
    #[serde(default)]
    pub sides: Vec<String>,
    pub jar: String,
    #[serde(default)]
    pub classpath: Vec<String>,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub outputs: HashMap<String, String>,
}
