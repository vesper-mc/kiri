use std::fmt;

use serde::{Deserialize, Serialize};

use crate::side::Side;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LoaderKind {
    Fabric,
    Forge,
    Quilt,
    NeoForge,
    Paper,
}

impl LoaderKind {
    pub fn supports(self, side: Side) -> bool {
        match self {
            Self::Fabric | Self::Forge | Self::Quilt | Self::NeoForge => true,
            Self::Paper => side.is_server(),
        }
    }

    pub fn is_plugin_loader(self) -> bool {
        self == Self::Paper
    }
}

impl fmt::Display for LoaderKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Fabric => "fabric",
            Self::Forge => "forge",
            Self::Quilt => "quilt",
            Self::NeoForge => "neoforge",
            Self::Paper => "paper",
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

    pub fn paper(version: impl Into<String>) -> Self {
        Self {
            kind: LoaderKind::Paper,
            version: version.into(),
        }
    }
}

impl fmt::Display for Loader {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.kind, self.version)
    }
}
