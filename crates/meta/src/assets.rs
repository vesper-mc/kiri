use std::collections::HashMap;

use serde::Deserialize;

/// `is_virtual` lays the objects out by name below `assets/virtual/<id>`; `map_to_resources`
/// asks for them in the game directory's `resources`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AssetIndex {
    pub objects: HashMap<String, AssetObject>,
    #[serde(default)]
    pub map_to_resources: bool,
    #[serde(default, rename = "virtual")]
    pub is_virtual: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct AssetObject {
    pub hash: String,
    pub size: u64,
}
