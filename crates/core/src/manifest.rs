pub mod reconcile;

use std::{
    collections::{BTreeMap, HashSet},
    fmt, fs,
    path::{Component, Path, PathBuf},
};

use kiri_meta::{
    loader::{Loader, LoaderKind},
    side::Side,
};
use kiri_registry::nameable::compare_names;
use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{self, MapAccess, Visitor},
    ser::SerializeMap,
};

use crate::{
    dedicated_server::{self, properties::Properties},
    error::{Error, Result},
    instance::{QuickPlay, Resolution},
    options::Options,
    registry::instance::validate_name,
    server::Server,
};

pub const DEFAULT_MANIFEST_FILE: &str = "kiri.toml";

const MULTI_INSTANCE_KEY: &str = "instances";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ManifestLayout {
    Single,
    Multi,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub layout: ManifestLayout,
    pub instances: Vec<InstanceManifest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedManifest {
    pub path: PathBuf,
    pub base_dir: PathBuf,
    pub manifest: Manifest,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceManifest {
    pub name: String,
    pub description: Option<String>,
    pub version: String,
    pub side: Side,
    pub loader: Option<LoaderSpec>,
    pub memory: Option<u32>,
    pub java: Option<PathBuf>,
    pub jvm_args: Vec<String>,
    pub resolution: Option<Resolution>,
    pub demo: bool,
    pub quick_play: Option<QuickPlay>,
    pub quick_play_path: Option<PathBuf>,
    pub wrapper: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub mods: BTreeMap<String, ContentSpec>,
    pub plugins: BTreeMap<String, ContentSpec>,
    pub resourcepacks: BTreeMap<String, ContentSpec>,
    pub shaderpacks: BTreeMap<String, ContentSpec>,
    pub datapacks: BTreeMap<String, BTreeMap<String, ContentSpec>>,
    pub options: BTreeMap<String, String>,
    pub servers: Vec<Server>,
    pub overrides: Option<PathBuf>,
    pub files: BTreeMap<String, FileSpec>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoaderSpec {
    pub kind: LoaderKind,
    /// `None` means unpinned (`*` / `latest` / omitted).
    pub version: Option<String>,
}

impl LoaderSpec {
    pub fn pinned(kind: LoaderKind, version: impl Into<String>) -> Self {
        Self {
            kind,
            version: Some(version.into()),
        }
    }

    pub fn unpinned(kind: LoaderKind) -> Self {
        Self {
            kind,
            version: None,
        }
    }

    pub fn from_loader(loader: &Loader, pinned: bool) -> Self {
        Self {
            kind: loader.kind,
            version: pinned.then(|| loader.version.clone()),
        }
    }
}

impl fmt::Display for LoaderSpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.version {
            Some(version) => write!(f, "{} {version}", self.kind),
            None => write!(f, "{}", self.kind),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentSpec {
    pub source: ContentSource,
    pub enabled: bool,
}

impl ContentSpec {
    pub fn modrinth(version: Option<String>, enabled: bool) -> Self {
        Self {
            source: ContentSource::Modrinth { version },
            enabled,
        }
    }

    pub fn file(path: impl Into<PathBuf>, enabled: bool) -> Self {
        Self {
            source: ContentSource::File(path.into()),
            enabled,
        }
    }

    fn is_compact_string(&self) -> bool {
        self.enabled && matches!(self.source, ContentSource::Modrinth { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentSource {
    Modrinth { version: Option<String> },
    File(PathBuf),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileSpec {
    Source(PathBuf),
    Content(String),
}

impl FileSpec {
    fn is_compact_string(&self) -> bool {
        matches!(self, Self::Source(_))
    }
}

/// Resolves a CLI manifest path argument: defaults to `kiri.toml`, and treats a directory as `<dir>/kiri.toml`.
pub fn resolve_manifest_path(path: Option<&Path>) -> PathBuf {
    match path {
        None => PathBuf::from(DEFAULT_MANIFEST_FILE),
        Some(path) if path.is_dir() => path.join(DEFAULT_MANIFEST_FILE),
        Some(path) => path.to_path_buf(),
    }
}

pub fn resolve_relative(base_dir: &Path, path: &Path) -> PathBuf {
    if path.is_absolute() {
        path.to_path_buf()
    } else {
        base_dir.join(path)
    }
}

impl InstanceManifest {
    pub fn new(name: impl Into<String>, version: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            description: None,
            version: version.into(),
            side: Side::Client,
            loader: None,
            memory: None,
            java: None,
            jvm_args: Vec::new(),
            resolution: None,
            demo: false,
            quick_play: None,
            quick_play_path: None,
            wrapper: Vec::new(),
            env: BTreeMap::new(),
            mods: BTreeMap::new(),
            plugins: BTreeMap::new(),
            resourcepacks: BTreeMap::new(),
            shaderpacks: BTreeMap::new(),
            datapacks: BTreeMap::new(),
            options: BTreeMap::new(),
            servers: Vec::new(),
            overrides: None,
            files: BTreeMap::new(),
        }
    }
}

impl Manifest {
    pub fn single(instance: InstanceManifest) -> Self {
        Self {
            layout: ManifestLayout::Single,
            instances: vec![instance],
        }
    }

    pub fn multi(instances: Vec<InstanceManifest>) -> Self {
        Self {
            layout: ManifestLayout::Multi,
            instances,
        }
    }

    pub fn load(path: &Path) -> Result<LoadedManifest> {
        let content = fs::read_to_string(path).map_err(|source| Error::io(path, source))?;
        let manifest = Self::parse(&content)?;
        let base_dir = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
            _ => PathBuf::from("."),
        };
        Ok(LoadedManifest {
            path: path.to_path_buf(),
            base_dir,
            manifest,
        })
    }

    pub fn parse(input: &str) -> Result<Self> {
        let table: toml::Table = toml::from_str(input)?;
        if table.is_empty() {
            return Err(invalid("manifest is empty"));
        }

        if table.contains_key(MULTI_INSTANCE_KEY) {
            let extra: Vec<&str> = table
                .keys()
                .filter(|key| key.as_str() != MULTI_INSTANCE_KEY)
                .map(String::as_str)
                .collect();
            if !extra.is_empty() {
                return Err(invalid(format!(
                    "cannot mix top-level fields ({}) with [{MULTI_INSTANCE_KEY}]",
                    extra.join(", ")
                )));
            }

            let raw: RawMultiManifest = toml::from_str(input)?;
            if raw.instances.is_empty() {
                return Err(invalid("manifest defines no instances"));
            }

            let mut instances = Vec::with_capacity(raw.instances.len());
            for (key, spec) in raw.instances {
                if let Some(explicit) = &spec.name
                    && explicit != &key
                {
                    return Err(invalid(format!(
                        "instance '{key}' declares a conflicting name '{explicit}'"
                    )));
                }
                let instance = spec.into_instance(key)?;
                instances.push(instance);
            }

            let manifest = Self {
                layout: ManifestLayout::Multi,
                instances,
            };
            manifest.validate()?;
            return Ok(manifest);
        }

        let raw: RawInstanceSpec = toml::from_str(input)?;
        let Some(name) = raw.name.clone() else {
            return Err(invalid(
                "missing required field 'name' (or define instances under [instances.<name>])",
            ));
        };
        let instance = raw.into_instance(name)?;
        let manifest = Self {
            layout: ManifestLayout::Single,
            instances: vec![instance],
        };
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<()> {
        if self.instances.is_empty() {
            return Err(invalid("manifest defines no instances"));
        }

        if self.layout == ManifestLayout::Single && self.instances.len() != 1 {
            return Err(invalid(
                "single-instance manifest must contain exactly one instance",
            ));
        }

        let mut seen_names: Vec<&str> = Vec::with_capacity(self.instances.len());
        for instance in &self.instances {
            validate_instance(instance)?;
            if let Some(existing) = seen_names
                .iter()
                .find(|existing| compare_names(existing, &instance.name).is_eq())
            {
                return Err(invalid(format!(
                    "duplicate instance name '{}' (conflicts with '{existing}')",
                    instance.name
                )));
            }
            seen_names.push(&instance.name);
        }

        Ok(())
    }

    pub fn to_toml(&self) -> Result<String> {
        self.validate()?;
        match self.layout {
            ManifestLayout::Single => {
                let raw = SerializableInstance::from_manifest(&self.instances[0], true);
                Ok(toml::to_string_pretty(&raw)?)
            }
            ManifestLayout::Multi => {
                let mut instances = BTreeMap::new();
                for instance in &self.instances {
                    instances.insert(
                        instance.name.clone(),
                        SerializableInstance::from_manifest(instance, false),
                    );
                }
                let raw = SerializableMultiManifest { instances };
                Ok(toml::to_string_pretty(&raw)?)
            }
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let encoded = self.to_toml()?;
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        kiri_fs::write(path, encoded).map_err(|source| Error::io(path, source))
    }

    /// Selects the requested instances (case-insensitively), or all instances if `filter` is empty.
    pub fn select(&self, filter: &[String]) -> Result<Vec<&InstanceManifest>> {
        if filter.is_empty() {
            return Ok(self.instances.iter().collect());
        }

        let mut selected = Vec::with_capacity(filter.len());
        for requested in filter {
            let Some(found) = self
                .instances
                .iter()
                .find(|instance| compare_names(&instance.name, requested).is_eq())
            else {
                return Err(Error::NotFound {
                    what: "manifest instance",
                    name: requested.clone(),
                });
            };
            if !selected.iter().any(|existing: &&InstanceManifest| {
                compare_names(&existing.name, &found.name).is_eq()
            }) {
                selected.push(found);
            }
        }

        Ok(selected)
    }
}

fn validate_instance(instance: &InstanceManifest) -> Result<()> {
    validate_name(&instance.name)?;

    if instance.version.trim().is_empty() || instance.version.trim() != instance.version {
        return Err(invalid(format!(
            "instance '{}': invalid Minecraft version {:?}",
            instance.name, instance.version
        )));
    }
    kiri_fs::safe_segment(&instance.version)?;

    if let Some(loader) = &instance.loader {
        dedicated_server::ensure_side_supported(loader.kind, instance.side)?;
        if let Some(version) = &loader.version {
            if version.trim().is_empty() || version.trim() != version {
                return Err(invalid(format!(
                    "instance '{}': invalid loader version {:?}",
                    instance.name, version
                )));
            }
            kiri_fs::safe_segment(version)?;
        }
    }

    if instance.memory == Some(0) {
        return Err(invalid(format!(
            "instance '{}': memory must be greater than zero",
            instance.name
        )));
    }

    if let Some(java) = &instance.java
        && java.as_os_str().is_empty()
    {
        return Err(invalid(format!(
            "instance '{}': java path cannot be empty",
            instance.name
        )));
    }

    if let Some(empty) = instance.jvm_args.iter().find(|arg| arg.trim().is_empty()) {
        return Err(invalid(format!(
            "instance '{}': jvm_args cannot contain an empty argument ({empty:?})",
            instance.name
        )));
    }

    if let Some(resolution) = instance.resolution {
        if instance.side.is_server() {
            return Err(invalid(format!(
                "instance '{}': resolution is only valid for client instances",
                instance.name
            )));
        }
        if resolution.width == 0 || resolution.height == 0 {
            return Err(invalid(format!(
                "instance '{}': resolution dimensions must be greater than zero",
                instance.name
            )));
        }
    }

    if instance.demo && instance.side.is_server() {
        return Err(invalid(format!(
            "instance '{}': demo mode is only valid for client instances",
            instance.name
        )));
    }

    if let Some(quick_play) = &instance.quick_play {
        if instance.side.is_server() {
            return Err(invalid(format!(
                "instance '{}': quick_play is only valid for client instances",
                instance.name
            )));
        }
        let target = match quick_play {
            QuickPlay::Singleplayer(target)
            | QuickPlay::Multiplayer(target)
            | QuickPlay::Realms(target) => target,
        };
        if target.trim().is_empty() {
            return Err(invalid(format!(
                "instance '{}': quick_play target cannot be empty",
                instance.name
            )));
        }
    }

    if let Some(path) = &instance.quick_play_path {
        if instance.side.is_server() {
            return Err(invalid(format!(
                "instance '{}': quick_play_path is only valid for client instances",
                instance.name
            )));
        }
        if path.as_os_str().is_empty() {
            return Err(invalid(format!(
                "instance '{}': quick_play_path cannot be empty",
                instance.name
            )));
        }
    }

    if instance
        .wrapper
        .first()
        .is_some_and(|first| first.trim().is_empty())
    {
        return Err(invalid(format!(
            "instance '{}': wrapper command cannot be empty",
            instance.name
        )));
    }

    for (key, value) in &instance.env {
        if key.is_empty() || key.contains(['=', '\0']) || value.contains('\0') {
            return Err(invalid(format!(
                "instance '{}': invalid environment variable {key:?}",
                instance.name
            )));
        }
    }

    if !instance.mods.is_empty() {
        match instance.loader.as_ref().map(|loader| loader.kind) {
            None => {
                return Err(invalid(format!(
                    "instance '{}': [mods] requires a mod loader (fabric, forge, quilt, or neoforge)",
                    instance.name
                )));
            }
            Some(kind) if kind.is_plugin_loader() => {
                return Err(invalid(format!(
                    "instance '{}': {kind} servers use [plugins], not [mods]",
                    instance.name
                )));
            }
            Some(_) => {}
        }
    }

    if !instance.plugins.is_empty()
        && !instance
            .loader
            .as_ref()
            .is_some_and(|loader| loader.kind.is_plugin_loader())
    {
        return Err(invalid(format!(
            "instance '{}': [plugins] requires a paper server",
            instance.name
        )));
    }

    if !instance.resourcepacks.is_empty() && instance.side.is_server() {
        return Err(invalid(format!(
            "instance '{}': [resourcepacks] is only valid for client instances",
            instance.name
        )));
    }

    if !instance.shaderpacks.is_empty() && instance.side.is_server() {
        return Err(invalid(format!(
            "instance '{}': [shaderpacks] is only valid for client instances",
            instance.name
        )));
    }

    validate_content_map(&instance.name, "mods", ".jar", &instance.mods)?;
    validate_content_map(&instance.name, "plugins", ".jar", &instance.plugins)?;
    validate_content_map(
        &instance.name,
        "resourcepacks",
        ".zip",
        &instance.resourcepacks,
    )?;
    validate_content_map(&instance.name, "shaderpacks", ".zip", &instance.shaderpacks)?;

    let mut seen_worlds: Vec<&str> = Vec::with_capacity(instance.datapacks.len());
    for (world, entries) in &instance.datapacks {
        if world.trim().is_empty()
            || world.trim() != world
            || world.contains(['/', '\\', '\0'])
            || world == "."
            || world == ".."
        {
            return Err(invalid(format!(
                "instance '{}': invalid datapack world name {world:?}",
                instance.name
            )));
        }
        if let Some(existing) = seen_worlds
            .iter()
            .find(|existing| compare_names(existing, world).is_eq())
        {
            return Err(invalid(format!(
                "instance '{}': duplicate datapack world '{world}' (conflicts with '{existing}')",
                instance.name
            )));
        }
        seen_worlds.push(world);
        validate_content_map(
            &instance.name,
            &format!("datapacks.{world}"),
            ".zip",
            entries,
        )?;
    }

    for (key, value) in &instance.options {
        match instance.side {
            Side::Client => Options::default().set(key, value)?,
            Side::Server => Properties::default().set(key, value)?,
        }
    }

    if !instance.servers.is_empty() && instance.side.is_server() {
        return Err(invalid(format!(
            "instance '{}': [[servers]] is only valid for client instances",
            instance.name
        )));
    }

    let mut seen_servers = HashSet::new();
    for server in &instance.servers {
        if server.name.trim().is_empty() {
            return Err(invalid(format!(
                "instance '{}': server name cannot be empty",
                instance.name
            )));
        }
        if server.address.trim().is_empty() {
            return Err(invalid(format!(
                "instance '{}': server '{}' has an empty address",
                instance.name, server.name
            )));
        }
        if !seen_servers.insert(server.name.as_str()) {
            return Err(invalid(format!(
                "instance '{}': duplicate server '{}'",
                instance.name, server.name
            )));
        }
    }

    if let Some(overrides) = &instance.overrides
        && overrides.as_os_str().is_empty()
    {
        return Err(invalid(format!(
            "instance '{}': overrides path cannot be empty",
            instance.name
        )));
    }

    let mut normalized_targets = HashSet::new();
    for (target, spec) in &instance.files {
        let _ = kiri_fs::safe_join(Path::new("."), target)?;
        let normalized = normalize_relative_path(target);
        if !normalized_targets.insert(normalized) {
            return Err(invalid(format!(
                "instance '{}': duplicate target file '{target}'",
                instance.name
            )));
        }
        if let FileSpec::Source(path) = spec
            && path.as_os_str().is_empty()
        {
            return Err(invalid(format!(
                "instance '{}': file '{target}' has an empty source path",
                instance.name
            )));
        }
    }

    Ok(())
}

fn validate_content_map(
    instance_name: &str,
    section: &str,
    expected_ext: &str,
    entries: &BTreeMap<String, ContentSpec>,
) -> Result<()> {
    let mut seen: Vec<&str> = Vec::with_capacity(entries.len());
    for (key, spec) in entries {
        if key.is_empty()
            || key.trim() != key
            || key.contains(char::is_control)
            || key.contains(char::is_whitespace)
        {
            return Err(invalid(format!(
                "instance '{instance_name}': invalid entry key {key:?} in [{section}]"
            )));
        }
        if let Some(existing) = seen
            .iter()
            .find(|existing| compare_names(existing, key).is_eq())
        {
            return Err(invalid(format!(
                "instance '{instance_name}': duplicate entry '{key}' in [{section}] (conflicts with '{existing}')"
            )));
        }
        seen.push(key);

        match &spec.source {
            ContentSource::Modrinth { version } => {
                if key.contains(['/', '\\', '?', '#']) || key.contains("..") {
                    return Err(invalid(format!(
                        "instance '{instance_name}': invalid Modrinth project {key:?} in [{section}]"
                    )));
                }
                if let Some(version) = version
                    && (version.trim().is_empty()
                        || version.trim() != version
                        || version.contains(char::is_control))
                {
                    return Err(invalid(format!(
                        "instance '{instance_name}': invalid version {version:?} for '{key}' in [{section}]"
                    )));
                }
            }
            ContentSource::File(path) => {
                if path.as_os_str().is_empty() {
                    return Err(invalid(format!(
                        "instance '{instance_name}': entry '{key}' in [{section}] has an empty file path"
                    )));
                }
                let valid_file = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_suffix(expected_ext))
                    .is_some_and(|stem| !stem.is_empty());
                if !valid_file {
                    return Err(invalid(format!(
                        "instance '{instance_name}': file '{}' for '{key}' in [{section}] must be a *{expected_ext} file",
                        path.display()
                    )));
                }
            }
        }
    }

    Ok(())
}

pub(crate) fn normalize_relative_path(relative: &str) -> String {
    Path::new(relative)
        .components()
        .filter_map(|component| match component {
            Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::InvalidManifest {
        reason: reason.into(),
    }
}

fn parse_loader_kind(text: &str) -> std::result::Result<Option<LoaderKind>, String> {
    match text {
        "vanilla" => Ok(None),
        "fabric" => Ok(Some(LoaderKind::Fabric)),
        "forge" => Ok(Some(LoaderKind::Forge)),
        "quilt" => Ok(Some(LoaderKind::Quilt)),
        "neoforge" | "neo" => Ok(Some(LoaderKind::NeoForge)),
        "paper" => Ok(Some(LoaderKind::Paper)),
        other => Err(format!(
            "unknown loader '{other}': expected vanilla, fabric, forge, quilt, neoforge, or paper"
        )),
    }
}

fn normalize_version_spec(raw: String) -> std::result::Result<Option<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("version cannot be empty (use \"*\" for latest)".to_owned());
    }
    if trimmed == "*" || trimmed.eq_ignore_ascii_case("latest") {
        Ok(None)
    } else {
        Ok(Some(raw))
    }
}

fn parse_resolution_str(text: &str) -> std::result::Result<Resolution, String> {
    let Some((width, height)) = text.split_once(['x', 'X']) else {
        return Err(format!(
            "invalid resolution '{text}': expected '<width>x<height>' or {{ width = ..., height = ... }}"
        ));
    };
    let width: u32 = width
        .trim()
        .parse()
        .map_err(|_| format!("invalid resolution width in '{text}'"))?;
    let height: u32 = height
        .trim()
        .parse()
        .map_err(|_| format!("invalid resolution height in '{text}'"))?;
    if width == 0 || height == 0 {
        return Err("resolution dimensions must be greater than zero".to_owned());
    }
    Ok(Resolution { width, height })
}

// --- Raw deserialization types ---

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawMultiManifest {
    instances: BTreeMap<String, RawInstanceSpec>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInstanceSpec {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    description: Option<String>,
    version: String,
    #[serde(default)]
    side: Side,
    #[serde(default)]
    loader: Option<RawLoader>,
    #[serde(default)]
    memory: Option<u32>,
    #[serde(default)]
    java: Option<PathBuf>,
    #[serde(default)]
    jvm_args: Vec<String>,
    #[serde(default)]
    resolution: Option<RawResolution>,
    #[serde(default)]
    demo: bool,
    #[serde(default)]
    quick_play: Option<RawQuickPlay>,
    #[serde(default)]
    quick_play_path: Option<PathBuf>,
    #[serde(default)]
    wrapper: Vec<String>,
    #[serde(default)]
    env: BTreeMap<String, String>,
    #[serde(default)]
    mods: BTreeMap<String, RawContentSpec>,
    #[serde(default)]
    plugins: BTreeMap<String, RawContentSpec>,
    #[serde(default)]
    resourcepacks: BTreeMap<String, RawContentSpec>,
    #[serde(default)]
    shaderpacks: BTreeMap<String, RawContentSpec>,
    #[serde(default)]
    datapacks: BTreeMap<String, BTreeMap<String, RawContentSpec>>,
    #[serde(default)]
    options: BTreeMap<String, RawOptionValue>,
    #[serde(default)]
    servers: Vec<RawServer>,
    #[serde(default)]
    overrides: Option<PathBuf>,
    #[serde(default)]
    files: BTreeMap<String, RawFileSpec>,
}

impl RawInstanceSpec {
    fn into_instance(self, name: String) -> Result<InstanceManifest> {
        let loader = self.loader.and_then(|raw| raw.0);
        let resolution = self.resolution.map(|raw| raw.0);
        let quick_play = self.quick_play.map(QuickPlay::from);
        let convert_map = |map: BTreeMap<String, RawContentSpec>| -> BTreeMap<String, ContentSpec> {
            map.into_iter().map(|(k, v)| (k, v.0)).collect()
        };
        let datapacks = self
            .datapacks
            .into_iter()
            .map(|(world, map)| (world, convert_map(map)))
            .collect();
        let options = self.options.into_iter().map(|(k, v)| (k, v.0)).collect();
        let servers = self
            .servers
            .into_iter()
            .map(|server| Server {
                name: server.name,
                address: server.address,
            })
            .collect();
        let files = self
            .files
            .into_iter()
            .map(|(target, spec)| (target, spec.0))
            .collect();

        Ok(InstanceManifest {
            name,
            description: self.description,
            version: self.version,
            side: self.side,
            loader,
            memory: self.memory,
            java: self.java,
            jvm_args: self.jvm_args,
            resolution,
            demo: self.demo,
            quick_play,
            quick_play_path: self.quick_play_path,
            wrapper: self.wrapper,
            env: self.env,
            mods: convert_map(self.mods),
            plugins: convert_map(self.plugins),
            resourcepacks: convert_map(self.resourcepacks),
            shaderpacks: convert_map(self.shaderpacks),
            datapacks,
            options,
            servers,
            overrides: self.overrides,
            files,
        })
    }
}

struct RawLoader(Option<LoaderSpec>);

impl<'de> Deserialize<'de> for RawLoader {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct LoaderVisitor;

        impl<'de> Visitor<'de> for LoaderVisitor {
            type Value = RawLoader;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a loader string (e.g. \"fabric 0.16.10\") or table ({ kind = \"fabric\", version = \"...\" })")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<RawLoader, E> {
                let mut parts = value.split_whitespace();
                let Some(kind_str) = parts.next() else {
                    return Err(E::custom("loader cannot be empty"));
                };
                let kind = parse_loader_kind(kind_str).map_err(E::custom)?;
                let version_part = parts.next();
                if parts.next().is_some() {
                    return Err(E::custom(format!(
                        "invalid loader '{value}': expected '<kind>' or '<kind> <version>'"
                    )));
                }
                match (kind, version_part) {
                    (None, None) => Ok(RawLoader(None)),
                    (None, Some(_)) => Err(E::custom("vanilla loader does not take a version")),
                    (Some(kind), None) => Ok(RawLoader(Some(LoaderSpec::unpinned(kind)))),
                    (Some(kind), Some(raw_ver)) => {
                        let version =
                            normalize_version_spec(raw_ver.to_owned()).map_err(E::custom)?;
                        Ok(RawLoader(Some(LoaderSpec { kind, version })))
                    }
                }
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<RawLoader, M::Error> {
                let mut kind: Option<String> = None;
                let mut version: Option<String> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "kind" => {
                            if kind.is_some() {
                                return Err(de::Error::duplicate_field("kind"));
                            }
                            kind = Some(map.next_value()?);
                        }
                        "version" => {
                            if version.is_some() {
                                return Err(de::Error::duplicate_field("version"));
                            }
                            version = Some(map.next_value()?);
                        }
                        other => {
                            return Err(de::Error::unknown_field(other, &["kind", "version"]));
                        }
                    }
                }

                let kind_str = kind.ok_or_else(|| de::Error::missing_field("kind"))?;
                let parsed_kind = parse_loader_kind(&kind_str).map_err(de::Error::custom)?;
                let normalized_version = match version {
                    Some(raw) => normalize_version_spec(raw).map_err(de::Error::custom)?,
                    None => None,
                };
                match (parsed_kind, normalized_version) {
                    (None, None) => Ok(RawLoader(None)),
                    (None, Some(_)) => {
                        Err(de::Error::custom("vanilla loader does not take a version"))
                    }
                    (Some(kind), version) => Ok(RawLoader(Some(LoaderSpec { kind, version }))),
                }
            }
        }

        deserializer.deserialize_any(LoaderVisitor)
    }
}

struct RawResolution(Resolution);

impl<'de> Deserialize<'de> for RawResolution {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct ResolutionVisitor;

        impl<'de> Visitor<'de> for ResolutionVisitor {
            type Value = RawResolution;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a resolution string like \"1920x1080\" or table { width = 1920, height = 1080 }")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<RawResolution, E> {
                parse_resolution_str(value)
                    .map(RawResolution)
                    .map_err(E::custom)
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<RawResolution, M::Error> {
                let mut width: Option<u32> = None;
                let mut height: Option<u32> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "width" => {
                            if width.is_some() {
                                return Err(de::Error::duplicate_field("width"));
                            }
                            width = Some(map.next_value()?);
                        }
                        "height" => {
                            if height.is_some() {
                                return Err(de::Error::duplicate_field("height"));
                            }
                            height = Some(map.next_value()?);
                        }
                        other => {
                            return Err(de::Error::unknown_field(other, &["width", "height"]));
                        }
                    }
                }
                let width = width.ok_or_else(|| de::Error::missing_field("width"))?;
                let height = height.ok_or_else(|| de::Error::missing_field("height"))?;
                Ok(RawResolution(Resolution { width, height }))
            }
        }

        deserializer.deserialize_any(ResolutionVisitor)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum RawQuickPlay {
    Singleplayer(String),
    Multiplayer(String),
    Realms(String),
}

impl From<RawQuickPlay> for QuickPlay {
    fn from(raw: RawQuickPlay) -> Self {
        match raw {
            RawQuickPlay::Singleplayer(target) => Self::Singleplayer(target),
            RawQuickPlay::Multiplayer(target) => Self::Multiplayer(target),
            RawQuickPlay::Realms(target) => Self::Realms(target),
        }
    }
}

impl From<&QuickPlay> for RawQuickPlay {
    fn from(qp: &QuickPlay) -> Self {
        match qp {
            QuickPlay::Singleplayer(target) => Self::Singleplayer(target.clone()),
            QuickPlay::Multiplayer(target) => Self::Multiplayer(target.clone()),
            QuickPlay::Realms(target) => Self::Realms(target.clone()),
        }
    }
}

struct RawContentSpec(ContentSpec);

impl<'de> Deserialize<'de> for RawContentSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct ContentVisitor;

        impl<'de> Visitor<'de> for ContentVisitor {
            type Value = RawContentSpec;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a version string (e.g. \"*\" or \"0.6.5\") or table ({ version = ..., file = ..., enabled = ... })")
            }

            fn visit_str<E: de::Error>(
                self,
                value: &str,
            ) -> std::result::Result<RawContentSpec, E> {
                let version = normalize_version_spec(value.to_owned()).map_err(E::custom)?;
                Ok(RawContentSpec(ContentSpec::modrinth(version, true)))
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<RawContentSpec, M::Error> {
                let mut version: Option<String> = None;
                let mut file: Option<PathBuf> = None;
                let mut enabled: Option<bool> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "version" => {
                            if version.is_some() {
                                return Err(de::Error::duplicate_field("version"));
                            }
                            version = Some(map.next_value()?);
                        }
                        "file" => {
                            if file.is_some() {
                                return Err(de::Error::duplicate_field("file"));
                            }
                            file = Some(map.next_value()?);
                        }
                        "enabled" => {
                            if enabled.is_some() {
                                return Err(de::Error::duplicate_field("enabled"));
                            }
                            enabled = Some(map.next_value()?);
                        }
                        other => {
                            return Err(de::Error::unknown_field(
                                other,
                                &["version", "file", "enabled"],
                            ));
                        }
                    }
                }

                if version.is_some() && file.is_some() {
                    return Err(de::Error::custom(
                        "content entry cannot set both 'version' and 'file'",
                    ));
                }

                let enabled = enabled.unwrap_or(true);
                let source = match file {
                    Some(path) => ContentSource::File(path),
                    None => {
                        let version = match version {
                            Some(raw) => normalize_version_spec(raw).map_err(de::Error::custom)?,
                            None => None,
                        };
                        ContentSource::Modrinth { version }
                    }
                };
                Ok(RawContentSpec(ContentSpec { source, enabled }))
            }
        }

        deserializer.deserialize_any(ContentVisitor)
    }
}

struct RawOptionValue(String);

impl<'de> Deserialize<'de> for RawOptionValue {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct OptionValueVisitor;

        impl Visitor<'_> for OptionValueVisitor {
            type Value = RawOptionValue;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string, boolean, integer, or number")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<RawOptionValue, E> {
                Ok(RawOptionValue(v.to_owned()))
            }

            fn visit_bool<E: de::Error>(self, v: bool) -> std::result::Result<RawOptionValue, E> {
                Ok(RawOptionValue(v.to_string()))
            }

            fn visit_i64<E: de::Error>(self, v: i64) -> std::result::Result<RawOptionValue, E> {
                Ok(RawOptionValue(v.to_string()))
            }

            fn visit_u64<E: de::Error>(self, v: u64) -> std::result::Result<RawOptionValue, E> {
                Ok(RawOptionValue(v.to_string()))
            }

            fn visit_f64<E: de::Error>(self, v: f64) -> std::result::Result<RawOptionValue, E> {
                if !v.is_finite() {
                    return Err(E::custom("option number must be finite"));
                }
                Ok(RawOptionValue(v.to_string()))
            }
        }

        deserializer.deserialize_any(OptionValueVisitor)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawServer {
    name: String,
    address: String,
}

struct RawFileSpec(FileSpec);

impl<'de> Deserialize<'de> for RawFileSpec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct FileVisitor;

        impl<'de> Visitor<'de> for FileVisitor {
            type Value = RawFileSpec;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a source file path string or table ({ source = \"...\" } or { content = \"...\" })")
            }

            fn visit_str<E: de::Error>(self, value: &str) -> std::result::Result<RawFileSpec, E> {
                Ok(RawFileSpec(FileSpec::Source(PathBuf::from(value))))
            }

            fn visit_map<M: MapAccess<'de>>(
                self,
                mut map: M,
            ) -> std::result::Result<RawFileSpec, M::Error> {
                let mut source: Option<PathBuf> = None;
                let mut content: Option<String> = None;
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "source" => {
                            if source.is_some() {
                                return Err(de::Error::duplicate_field("source"));
                            }
                            source = Some(map.next_value()?);
                        }
                        "content" => {
                            if content.is_some() {
                                return Err(de::Error::duplicate_field("content"));
                            }
                            content = Some(map.next_value()?);
                        }
                        other => {
                            return Err(de::Error::unknown_field(other, &["source", "content"]));
                        }
                    }
                }

                match (source, content) {
                    (Some(source), None) => Ok(RawFileSpec(FileSpec::Source(source))),
                    (None, Some(content)) => Ok(RawFileSpec(FileSpec::Content(content))),
                    (Some(_), Some(_)) => Err(de::Error::custom(
                        "file entry cannot set both 'source' and 'content'",
                    )),
                    (None, None) => Err(de::Error::custom(
                        "file entry must set either 'source' or 'content'",
                    )),
                }
            }
        }

        deserializer.deserialize_any(FileVisitor)
    }
}

// --- Serialization types (scalars/strings strictly ordered before tables) ---

#[derive(Serialize)]
struct SerializableMultiManifest<'a> {
    instances: BTreeMap<String, SerializableInstance<'a>>,
}

#[derive(Serialize)]
struct SerializableInstance<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'a str>,
    version: &'a str,
    #[serde(skip_serializing_if = "Side::is_client")]
    side: Side,
    #[serde(skip_serializing_if = "Option::is_none")]
    loader: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    memory: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    java: Option<&'a Path>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    jvm_args: &'a Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    resolution: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    demo: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    quick_play_path: Option<&'a Path>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    wrapper: &'a Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    overrides: Option<&'a Path>,
    #[serde(skip_serializing_if = "Option::is_none")]
    quick_play: Option<RawQuickPlay>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    env: &'a BTreeMap<String, String>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "serialize_content_map"
    )]
    mods: &'a BTreeMap<String, ContentSpec>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "serialize_content_map"
    )]
    plugins: &'a BTreeMap<String, ContentSpec>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "serialize_content_map"
    )]
    resourcepacks: &'a BTreeMap<String, ContentSpec>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "serialize_content_map"
    )]
    shaderpacks: &'a BTreeMap<String, ContentSpec>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "serialize_datapacks_map"
    )]
    datapacks: &'a BTreeMap<String, BTreeMap<String, ContentSpec>>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    options: &'a BTreeMap<String, String>,
    #[serde(
        skip_serializing_if = "BTreeMap::is_empty",
        serialize_with = "serialize_file_map"
    )]
    files: &'a BTreeMap<String, FileSpec>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    servers: Vec<RawServer>,
}

impl<'a> SerializableInstance<'a> {
    fn from_manifest(instance: &'a InstanceManifest, include_name: bool) -> Self {
        Self {
            name: include_name.then_some(instance.name.as_str()),
            description: instance.description.as_deref(),
            version: &instance.version,
            side: instance.side,
            loader: instance.loader.as_ref().map(ToString::to_string),
            memory: instance.memory,
            java: instance.java.as_deref(),
            jvm_args: &instance.jvm_args,
            resolution: instance
                .resolution
                .map(|resolution| format!("{}x{}", resolution.width, resolution.height)),
            demo: instance.demo,
            quick_play_path: instance.quick_play_path.as_deref(),
            wrapper: &instance.wrapper,
            overrides: instance.overrides.as_deref(),
            quick_play: instance.quick_play.as_ref().map(RawQuickPlay::from),
            env: &instance.env,
            mods: &instance.mods,
            plugins: &instance.plugins,
            resourcepacks: &instance.resourcepacks,
            shaderpacks: &instance.shaderpacks,
            datapacks: &instance.datapacks,
            options: &instance.options,
            files: &instance.files,
            servers: instance
                .servers
                .iter()
                .map(|server| RawServer {
                    name: server.name.clone(),
                    address: server.address.clone(),
                })
                .collect(),
        }
    }
}

struct ContentMapRef<'a>(&'a BTreeMap<String, ContentSpec>);

impl Serialize for ContentMapRef<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serialize_content_map(self.0, serializer)
    }
}

fn serialize_content_map<S: Serializer>(
    map: &BTreeMap<String, ContentSpec>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    let mut state = serializer.serialize_map(Some(map.len()))?;
    for (key, value) in map {
        if value.is_compact_string() {
            state.serialize_entry(key, &SerializableContentSpec(value))?;
        }
    }
    for (key, value) in map {
        if !value.is_compact_string() {
            state.serialize_entry(key, &SerializableContentSpec(value))?;
        }
    }
    state.end()
}

fn serialize_datapacks_map<S: Serializer>(
    map: &BTreeMap<String, BTreeMap<String, ContentSpec>>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    let mut state = serializer.serialize_map(Some(map.len()))?;
    for (world, entries) in map {
        state.serialize_entry(world, &ContentMapRef(entries))?;
    }
    state.end()
}

struct SerializableContentSpec<'a>(&'a ContentSpec);

impl Serialize for SerializableContentSpec<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match &self.0.source {
            ContentSource::Modrinth { version } if self.0.enabled => {
                serializer.serialize_str(version.as_deref().unwrap_or("*"))
            }
            ContentSource::Modrinth { version } => {
                #[derive(Serialize)]
                struct Entry<'a> {
                    #[serde(skip_serializing_if = "Option::is_none")]
                    version: Option<&'a str>,
                    enabled: bool,
                }
                Entry {
                    version: version.as_deref(),
                    enabled: self.0.enabled,
                }
                .serialize(serializer)
            }
            ContentSource::File(path) => {
                #[derive(Serialize)]
                struct Entry<'a> {
                    file: &'a Path,
                    #[serde(skip_serializing_if = "Option::is_none")]
                    enabled: Option<bool>,
                }
                Entry {
                    file: path.as_path(),
                    enabled: (!self.0.enabled).then_some(false),
                }
                .serialize(serializer)
            }
        }
    }
}

fn serialize_file_map<S: Serializer>(
    map: &BTreeMap<String, FileSpec>,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    let mut state = serializer.serialize_map(Some(map.len()))?;
    for (key, value) in map {
        if value.is_compact_string() {
            state.serialize_entry(key, &SerializableFileSpec(value))?;
        }
    }
    for (key, value) in map {
        if !value.is_compact_string() {
            state.serialize_entry(key, &SerializableFileSpec(value))?;
        }
    }
    state.end()
}

struct SerializableFileSpec<'a>(&'a FileSpec);

impl Serialize for SerializableFileSpec<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        match self.0 {
            FileSpec::Source(path) => path.serialize(serializer),
            FileSpec::Content(content) => {
                #[derive(Serialize)]
                struct Entry<'a> {
                    content: &'a str,
                }
                Entry { content }.serialize(serializer)
            }
        }
    }
}
