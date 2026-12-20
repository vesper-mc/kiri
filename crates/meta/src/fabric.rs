use serde::Deserialize;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LoaderEntry {
    pub loader: LoaderInfo,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct LoaderInfo {
    pub version: String,
    pub stable: bool,
}
