use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use crate::version::Download;

/// Platform name -> component name -> releases, newest first.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
pub struct RuntimeIndex {
    pub platforms: HashMap<String, HashMap<String, Vec<RuntimeRelease>>>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RuntimeRelease {
    pub manifest: Download,
    #[serde(default)]
    pub version: Option<RuntimeVersion>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RuntimeVersion {
    pub name: String,
    #[serde(default)]
    pub released: Option<String>,
}

impl RuntimeVersion {
    pub fn major_version(&self) -> Option<u32> {
        parse_version_major(&self.name)
    }
}

/// Parses the Java major version from a version string such as `"1.8.0_292"`, `"8u51"`, or `"21.0.13.1-1"`.
pub fn parse_version_major(version: &str) -> Option<u32> {
    let mut parts = version.split(['.', '-', '_', '+', 'u', 'U']);
    let first: u32 = parts.next()?.parse().ok()?;
    match first {
        0 => None,
        1 => parts.next()?.parse::<u32>().ok().filter(|major| *major > 0),
        major => Some(major),
    }
}

/// Keys of `files` are paths relative to the runtime directory.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RuntimeManifest {
    pub files: BTreeMap<String, RuntimeEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum RuntimeEntry {
    File {
        downloads: RuntimeFileDownloads,
        #[serde(default)]
        executable: bool,
    },
    Directory,
    Link {
        target: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct RuntimeFileDownloads {
    pub raw: Download,
}
