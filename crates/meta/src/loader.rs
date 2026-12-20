use std::fmt;

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Fabric,
    Forge,
    Quilt,
    NeoForge,
}

impl fmt::Display for LoaderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Fabric => "fabric",
            Self::Forge => "forge",
            Self::Quilt => "quilt",
            Self::NeoForge => "neoforge",
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loader {
    pub kind: LoaderKind,
    pub version: String,
}

impl Loader {
    pub fn fabric(version: impl Into<String>) -> Self {
        Self {
            kind: LoaderKind::Fabric,
            version: version.into(),
        }
    }

    pub fn forge(version: impl Into<String>) -> Self {
        Self {
            kind: LoaderKind::Forge,
            version: version.into(),
        }
    }

    pub fn quilt(version: impl Into<String>) -> Self {
        Self {
            kind: LoaderKind::Quilt,
            version: version.into(),
        }
    }

    pub fn neoforge(version: impl Into<String>) -> Self {
        Self {
            kind: LoaderKind::NeoForge,
            version: version.into(),
        }
    }
}

impl fmt::Display for Loader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.kind, self.version)
    }
}
