use serde::{Deserialize, Serialize};

use crate::version::{Arguments, JavaVersion, Library, Logging};

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VersionProfile {
    pub id: String,
    pub inherits_from: Option<String>,
    pub main_class: Option<String>,
    #[serde(default)]
    pub libraries: Vec<Library>,
    pub arguments: Option<Arguments>,
    pub minecraft_arguments: Option<String>,
    pub java_version: Option<JavaVersion>,
    pub logging: Option<Logging>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerProfile {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_version: Option<JavaVersion>,
    pub launch: ServerLaunchSpec,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<VerifiedFile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ServerLaunchSpec {
    /// Executable bundler jar (e.g. Paperclip) run with `-DbundlerRepoDir=<bundle_dir> -jar <jar>`.
    /// Both paths are relative to the Kiri data root.
    BundledJar { jar: String, bundle_dir: String },
    /// Forge 1.20.3+ bootstrap shim run with `-DlibraryDirectory=<libraries> -jar <libraries>/<library>`.
    ShimJar { library: String },
    /// Modern Forge (1.17.1-1.20.2) and NeoForge argument files inside `libraries/`.
    ArgsFile {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        unix: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        windows: Option<String>,
    },
    /// Legacy Forge (1.7-1.12) and Forge 1.13-1.16 manifest classpath servers.
    Classpath {
        main_class: String,
        /// Paths relative to `libraries/`.
        libraries: Vec<String>,
        #[serde(default)]
        include_server_jar: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VerifiedFile {
    /// Path relative to the Kiri data root.
    pub path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha1: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
}
