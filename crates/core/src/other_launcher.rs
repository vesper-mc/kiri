use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use directories::BaseDirs;
use kiri_meta::loader::Loader;
use serde::{Deserialize, de::DeserializeOwned};

use crate::error::{Error, Result};

const LAUNCHER_FILES: &[&str] = &[
    "assets",
    "bin",
    "libraries",
    "logs",
    "natives",
    "runtime",
    "treatment_tags.json",
    "versions",
    "webcache",
    "webcache2",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OtherLauncher {
    Official,
    Prism,
}

impl OtherLauncher {
    pub fn default_locations(self) -> Vec<PathBuf> {
        let Some(dirs) = BaseDirs::new() else {
            return Vec::new();
        };
        match self {
            Self::Official if cfg!(target_os = "macos") => vec![dirs.data_dir().join("minecraft")],
            Self::Official if cfg!(windows) => vec![dirs.data_dir().join(".minecraft")],
            Self::Official => vec![dirs.home_dir().join(".minecraft")],
            Self::Prism => vec![
                dirs.data_dir().join("PrismLauncher"),
                dirs.home_dir()
                    .join(".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher"),
            ],
        }
    }

    pub fn instances(self, location: &Path) -> Result<Vec<ForeignInstance>> {
        match self {
            Self::Official => official_instances(location),
            Self::Prism => prism_instances(location),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ForeignInstance {
    pub name: String,
    /// The official launcher also uses `latest-release` and `latest-snapshot`.
    pub version: String,
    pub loader: Option<Loader>,
    pub game_dir: PathBuf,
    pub jvm_args: Vec<String>,
    pub max_memory_mib: Option<u32>,
}

/// Whether a file at the top of a game directory belongs to the launcher, including its accounts.
pub(crate) fn is_launcher_file(name: &str) -> bool {
    name.starts_with("launcher_") || LAUNCHER_FILES.contains(&name)
}

#[derive(Deserialize)]
struct LauncherProfiles {
    #[serde(default)]
    profiles: BTreeMap<String, LauncherProfile>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LauncherProfile {
    #[serde(default)]
    name: String,
    last_version_id: String,
    game_dir: Option<PathBuf>,
    java_args: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InstalledVersion {
    inherits_from: Option<String>,
}

fn official_instances(location: &Path) -> Result<Vec<ForeignInstance>> {
    let Some(stored) = read_json::<LauncherProfiles>(&location.join("launcher_profiles.json"))?
    else {
        return Ok(Vec::new());
    };
    stored
        .profiles
        .into_values()
        .map(|profile| {
            let id = profile.last_version_id;
            let installed = location
                .join("versions")
                .join(&id)
                .join(format!("{id}.json"));
            let base = read_json::<InstalledVersion>(&installed)?
                .and_then(|version| version.inherits_from);
            let loader = base.as_deref().and_then(|base| installed_loader(&id, base));
            let (jvm_args, max_memory_mib) =
                split_memory(profile.java_args.as_deref().unwrap_or_default());
            Ok(ForeignInstance {
                name: if profile.name.is_empty() {
                    id.clone()
                } else {
                    profile.name
                },
                version: match (base, &loader) {
                    (Some(base), Some(_)) => base,
                    _ => id,
                },
                loader,
                game_dir: profile.game_dir.unwrap_or_else(|| location.to_path_buf()),
                jvm_args,
                max_memory_mib,
            })
        })
        .collect()
}

fn installed_loader(id: &str, minecraft_version: &str) -> Option<Loader> {
    let between = |prefix: &str| {
        id.strip_prefix(prefix)?
            .strip_suffix(minecraft_version)?
            .strip_suffix('-')
    };
    if let Some(version) = between("fabric-loader-") {
        return Some(Loader::fabric(version));
    }

    if let Some(version) = between("quilt-loader-") {
        return Some(Loader::quilt(version));
    }

    if let Some(version) = id.strip_prefix("neoforge-") {
        return Some(Loader::neoforge(version));
    }

    id.strip_prefix(minecraft_version)?
        .strip_prefix("-forge-")
        .map(Loader::forge)
}

#[derive(Deserialize)]
struct PrismPack {
    components: Vec<PrismComponent>,
}

#[derive(Deserialize)]
struct PrismComponent {
    uid: String,
    version: Option<String>,
}

fn prism_instances(location: &Path) -> Result<Vec<ForeignInstance>> {
    let settings = read_ini(&location.join("prismlauncher.cfg"))?;
    let directory = location.join(
        settings
            .get("InstanceDir")
            .map_or("instances", String::as_str),
    );
    let listing = match fs::read_dir(&directory) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(directory, source)),
    };

    let mut instances = Vec::new();
    for entry in listing {
        let path = entry
            .map_err(|source| Error::io(&directory, source))?
            .path();
        if let Some(pack) = read_json::<PrismPack>(&path.join("mmc-pack.json"))? {
            instances.extend(prism_instance(&path, pack)?);
        }
    }

    instances.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(instances)
}

fn prism_instance(path: &Path, pack: PrismPack) -> Result<Option<ForeignInstance>> {
    let mut minecraft_version = None;
    let mut loader = None;
    for component in pack.components {
        let Some(version) = component.version else {
            continue;
        };
        match component.uid.as_str() {
            "net.minecraft" => minecraft_version = Some(version),
            "net.fabricmc.fabric-loader" => loader = Some(Loader::fabric(version)),
            "org.quiltmc.quilt-loader" => loader = Some(Loader::quilt(version)),
            "net.minecraftforge" => loader = Some(Loader::forge(version)),
            "net.neoforged" => loader = Some(Loader::neoforge(version)),
            _ => {}
        }
    }

    let Some(version) = minecraft_version else {
        return Ok(None);
    };
    let settings = read_ini(&path.join("instance.cfg"))?;
    let overridden = |switch: &str, key: &str| {
        settings
            .get(switch)
            .filter(|value| *value == "true")
            .and_then(|_| settings.get(key))
    };
    let (jvm_args, memory_from_args) =
        split_memory(overridden("OverrideJavaArgs", "JvmArgs").map_or("", String::as_str));
    let game_dir = Some(path.join("minecraft"))
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| path.join(".minecraft"));
    Ok(Some(ForeignInstance {
        name: settings
            .get("name")
            .cloned()
            .or_else(|| Some(path.file_name()?.to_string_lossy().into_owned()))
            .unwrap_or_default(),
        version,
        loader,
        game_dir,
        jvm_args,
        max_memory_mib: overridden("OverrideMemory", "MaxMemAlloc")
            .and_then(|memory| memory.parse().ok())
            .or(memory_from_args),
    }))
}

fn split_memory(arguments: &str) -> (Vec<String>, Option<u32>) {
    let mut memory = None;
    let rest = arguments
        .split_whitespace()
        .filter(|argument| {
            let parsed = argument.strip_prefix("-Xmx").and_then(memory_mib);
            memory = parsed.or(memory);
            parsed.is_none()
        })
        .map(str::to_owned)
        .collect();
    (rest, memory)
}

fn memory_mib(size: &str) -> Option<u32> {
    match size.split_at_checked(size.len().checked_sub(1)?)? {
        (amount, "G" | "g") => amount.parse::<u32>().ok()?.checked_mul(1024),
        (amount, "M" | "m") => amount.parse().ok(),
        _ => None,
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match fs::read(path) {
        Ok(contents) => Ok(Some(serde_json::from_slice(&contents)?)),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(source) => Err(Error::io(path, source)),
    }
}

fn read_ini(path: &Path) -> Result<BTreeMap<String, String>> {
    match fs::read_to_string(path) {
        Ok(contents) => Ok(contents
            .lines()
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| {
                (
                    key.trim().to_owned(),
                    value.trim().trim_matches('"').to_owned(),
                )
            })
            .collect()),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(source) => Err(Error::io(path, source)),
    }
}
