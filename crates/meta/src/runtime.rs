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
