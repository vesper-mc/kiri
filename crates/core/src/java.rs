use std::{
    cmp::Reverse,
    collections::BTreeMap,
    env,
    ffi::OsStr,
    fs, io,
    path::{Component, Path, PathBuf},
};

use kiri_meta::{
    loader::LoaderKind, rules::Environment, runtime::RuntimeVersion, side::Side,
    version::JavaVersion,
};
use kiri_registry::PersistedRegistry;
use serde::Deserialize;
use tokio::task::JoinSet;

use crate::{
    error::{Error, Result},
    game_lock,
    install::runtime,
    instance::Instance,
    launch::{self, java::JavaSource},
    paths::Paths,
    registry::instance::InstanceRegistry,
};

pub use crate::install::runtime::{LEGACY_JAVA_MAJOR_VERSION, LEGACY_RUNTIME_COMPONENT};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagedRuntime {
    pub component: String,
    pub executable: Option<PathBuf>,
    pub version: Option<String>,
    pub major_version: Option<u32>,
    pub vendor: Option<String>,
    pub size: u64,
    pub healthy: bool,
    pub in_use_by: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SystemJava {
    pub executable: PathBuf,
    pub version: String,
    pub major_version: u32,
    pub vendor: Option<String>,
    pub source: JavaSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaInventory {
    pub managed: Vec<ManagedRuntime>,
    pub system: Vec<SystemJava>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedRuntime {
    pub component: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnusedRuntime {
    pub component: String,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaRequirement {
    pub component: String,
    pub major_version: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolutionSource {
    InstanceOverride,
    Managed { component: String },
    System { source: JavaSource },
    NotInstalled { component: String },
    Missing,
    UnknownVersion,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    NotInstalled,
    Mismatch,
    Broken,
    Missing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaCheck {
    pub instance: String,
    pub version: String,
    pub required: Option<JavaRequirement>,
    pub source: ResolutionSource,
    pub executable: Option<PathBuf>,
    pub detected_version: Option<String>,
    pub detected_major_version: Option<u32>,
    pub vendor: Option<String>,
    pub status: CheckStatus,
    pub note: Option<String>,
    pub offline_fallback: Option<SystemJava>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PartialJavaMeta {
    java_version: Option<JavaVersion>,
}

pub fn managed_component_of(paths: &Paths, executable: &Path) -> Option<String> {
    let runtimes = paths.runtimes();
    if let Ok(relative) = executable.strip_prefix(&runtimes) {
        return first_component(relative);
    }

    let canonical_runtimes = fs::canonicalize(&runtimes).ok()?;
    let canonical_exe = fs::canonicalize(executable).ok()?;
    let relative = canonical_exe.strip_prefix(canonical_runtimes).ok()?;
    first_component(relative)
}

fn first_component(relative: &Path) -> Option<String> {
    match relative.components().next()? {
        Component::Normal(segment) => {
            let name = segment.to_str()?;
            kiri_fs::safe_segment(name).ok()?;
            Some(name.to_owned())
        }
        _ => None,
    }
}

pub fn required_for_instance(paths: &Paths, instance: &Instance) -> Option<JavaRequirement> {
    let base = read_java_meta(&paths.version_json(&instance.version))?;
    let mut required = base.java_version.unwrap_or_else(legacy_java_version);
    if let Some(override_java) = loader_java_override(paths, instance) {
        required = override_java;
    }

    Some(JavaRequirement {
        component: required.component,
        major_version: required.major_version,
    })
}

pub fn runtime_usage(paths: &Paths) -> Result<BTreeMap<String, Vec<String>>> {
    let registry = InstanceRegistry::load(paths)?;
    let mut usage: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for instance in registry.entries() {
        if let Some(path) = &instance.java_path {
            if let Some(component) = managed_component_of(paths, path) {
                usage
                    .entry(component)
                    .or_default()
                    .push(instance.name.clone());
            }
            continue;
        }

        if let Some(base) = read_java_meta(&paths.version_json(&instance.version)) {
            let base_java = base.java_version.unwrap_or_else(legacy_java_version);
            usage
                .entry(base_java.component)
                .or_default()
                .push(instance.name.clone());
        }

        if let Some(override_java) = loader_java_override(paths, instance) {
            usage
                .entry(override_java.component)
                .or_default()
                .push(instance.name.clone());
        }
    }

    for names in usage.values_mut() {
        names.sort_unstable();
        names.dedup();
    }

    Ok(usage)
}

pub async fn list(paths: &Paths) -> Result<JavaInventory> {
    let environment = Environment::host();
    let java_home = env::var_os("JAVA_HOME");
    let path = env::var_os("PATH");
    let system_roots = launch::java::system_jvm_roots();
    list_with(
        paths,
        &environment,
        java_home.as_deref(),
        path.as_deref(),
        &system_roots,
    )
    .await
}

pub async fn list_with(
    paths: &Paths,
    environment: &Environment<'_>,
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
    system_roots: &[PathBuf],
) -> Result<JavaInventory> {
    let components = runtime::installed_components(paths)?;
    let usage = runtime_usage(paths)?;
    let cached_versions = cached_component_versions(paths, environment);
    let mut managed_entries = Vec::with_capacity(components.len());
    let mut probing = JoinSet::new();

    for (index, component) in components.into_iter().enumerate() {
        let root = paths.runtime(&component);
        let executable = runtime::find_installed_in(paths, environment, &component)?;
        let size = tokio::task::spawn_blocking(move || dir_size(&root)).await??;
        let in_use_by = usage.get(&component).cloned().unwrap_or_default();
        let (cached_version, cached_major) = cached_versions
            .get(&component)
            .cloned()
            .unwrap_or((None, None));
        if let Some(exe) = executable.clone() {
            probing.spawn(async move {
                let probed = launch::java::probe(&exe).await;
                (index, probed)
            });
        }
        managed_entries.push(ManagedRuntime {
            component,
            executable,
            version: cached_version,
            major_version: cached_major,
            vendor: None,
            size,
            healthy: false,
            in_use_by,
        });
    }

    while let Some(joined) = probing.join_next().await {
        let (index, probed) = joined?;
        if let Some(java) = probed {
            let entry = &mut managed_entries[index];
            entry.version = Some(java.version);
            entry.major_version = Some(java.major_version);
            entry.vendor = java.vendor;
            entry.healthy = true;
        }
    }

    managed_entries.sort_by(|left, right| {
        (Reverse(left.major_version.unwrap_or(0)), &left.component)
            .cmp(&(Reverse(right.major_version.unwrap_or(0)), &right.component))
    });

    let system = launch::java::detect_in(java_home, path, system_roots, Some(&paths.runtimes()))
        .await
        .into_iter()
        .map(|(java, source)| SystemJava {
            executable: java.executable,
            version: java.version,
            major_version: java.major_version,
            vendor: java.vendor,
            source,
        })
        .collect();

    Ok(JavaInventory {
        managed: managed_entries,
        system,
    })
}

pub fn remove(paths: &Paths, component: &str) -> Result<RemovedRuntime> {
    kiri_fs::safe_segment(component)?;
    let root = paths.runtime(component);
    if !root.is_dir() {
        return Err(Error::NotFound {
            what: "Java runtime",
            name: component.to_owned(),
        });
    }

    let lock = game_lock::require_runtime_unused(paths, component)?;
    if !root.is_dir() {
        return Err(Error::NotFound {
            what: "Java runtime",
            name: component.to_owned(),
        });
    }

    let size = dir_size(&root)?;
    let displaced = kiri_fs::temp_path(
        &paths.runtimes().join(format!(".removing.{component}")),
        "dir",
    );
    fs::rename(&root, &displaced).map_err(|source| Error::io(&root, source))?;
    let _ = kiri_fs::sync_parent_dir(&root);
    fs::remove_dir_all(&displaced).map_err(|source| Error::io(&displaced, source))?;

    let manifest = paths.runtime_manifest(component);
    if let Err(source) = fs::remove_file(&manifest)
        && source.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%source, "could not remove cached manifest {}", manifest.display());
    }

    drop(lock);
    let _ = fs::remove_file(paths.runtime_lock(component));
    let _ = fs::remove_dir(paths.runtimes());
    Ok(RemovedRuntime {
        component: component.to_owned(),
        size,
    })
}

pub fn unused_runtimes(paths: &Paths) -> Result<Vec<UnusedRuntime>> {
    let usage = runtime_usage(paths)?;
    let mut unused = Vec::new();
    for component in runtime::installed_components(paths)? {
        if usage.contains_key(&component) || game_lock::is_runtime_in_use(paths, &component)? {
            continue;
        }

        let size = dir_size(&paths.runtime(&component))?;
        unused.push(UnusedRuntime { component, size });
    }

    Ok(unused)
}

pub fn prune(paths: &Paths) -> Result<Vec<RemovedRuntime>> {
    let mut removed = Vec::new();
    for candidate in unused_runtimes(paths)? {
        match remove(paths, &candidate.component) {
            Ok(outcome) => removed.push(outcome),
            Err(Error::RuntimeInUse { .. } | Error::NotFound { .. }) => {}
            Err(error) => return Err(error),
        }
    }

    Ok(removed)
}

pub async fn check_instance(paths: &Paths, instance: &Instance) -> Result<JavaCheck> {
    let environment = Environment::host();
    let java_home = env::var_os("JAVA_HOME");
    let path = env::var_os("PATH");
    let system_roots = launch::java::system_jvm_roots();
    check_instance_with(
        paths,
        instance,
        &environment,
        java_home.as_deref(),
        path.as_deref(),
        &system_roots,
    )
    .await
}

pub async fn check_instance_with(
    paths: &Paths,
    instance: &Instance,
    environment: &Environment<'_>,
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
    system_roots: &[PathBuf],
) -> Result<JavaCheck> {
    let required = required_for_instance(paths, instance);
    if let Some(configured) = &instance.java_path {
        return Ok(check_override(instance, required, configured).await);
    }

    let Some(req) = required else {
        return Ok(JavaCheck {
            instance: instance.name.clone(),
            version: instance.version.clone(),
            required: None,
            source: ResolutionSource::UnknownVersion,
            executable: None,
            detected_version: None,
            detected_major_version: None,
            vendor: None,
            status: CheckStatus::NotInstalled,
            note: Some(format!(
                "version {} is not installed locally; launch online to download it",
                instance.version
            )),
            offline_fallback: None,
        });
    };

    if let Some(managed_exe) = runtime::find_installed_in(paths, environment, &req.component)? {
        return Ok(check_managed(instance, req, managed_exe).await);
    }

    let mojang_supported = runtime::platform_name(environment).is_some_and(|platform| {
        runtime::cached_index(paths).is_none_or(|index| {
            index
                .platforms
                .get(platform)
                .and_then(|components| components.get(&req.component))
                .is_some_and(|releases| !releases.is_empty())
        })
    });
    let detected =
        launch::java::detect_in(java_home, path, system_roots, Some(&paths.runtimes())).await;
    let best_system = detected
        .iter()
        .filter(|(java, _)| java.major_version == req.major_version)
        .min_by_key(|(java, source)| (*source, &java.executable))
        .or_else(|| {
            detected
                .iter()
                .min_by_key(|(java, source)| (*source, &java.executable))
        })
        .map(|(java, source)| SystemJava {
            executable: java.executable.clone(),
            version: java.version.clone(),
            major_version: java.major_version,
            vendor: java.vendor.clone(),
            source: *source,
        });

    if mojang_supported {
        return Ok(JavaCheck {
            instance: instance.name.clone(),
            version: instance.version.clone(),
            source: ResolutionSource::NotInstalled {
                component: req.component.clone(),
            },
            note: Some(format!(
                "run `java install {}` or launch online to download it",
                req.component
            )),
            required: Some(req),
            executable: None,
            detected_version: None,
            detected_major_version: None,
            vendor: None,
            status: CheckStatus::NotInstalled,
            offline_fallback: best_system,
        });
    }

    match best_system {
        Some(sys) => {
            let (status, note) = if sys.major_version == req.major_version {
                (CheckStatus::Ok, None)
            } else {
                (
                    CheckStatus::Mismatch,
                    Some(format!(
                        "Java {} found, but Minecraft {} requires Java {}",
                        sys.major_version, instance.version, req.major_version
                    )),
                )
            };
            Ok(JavaCheck {
                instance: instance.name.clone(),
                version: instance.version.clone(),
                required: Some(req),
                source: ResolutionSource::System { source: sys.source },
                executable: Some(sys.executable),
                detected_version: Some(sys.version),
                detected_major_version: Some(sys.major_version),
                vendor: sys.vendor,
                status,
                note,
                offline_fallback: None,
            })
        }
        None => Ok(JavaCheck {
            instance: instance.name.clone(),
            version: instance.version.clone(),
            required: Some(req),
            source: ResolutionSource::Missing,
            executable: None,
            detected_version: None,
            detected_major_version: None,
            vendor: None,
            status: CheckStatus::Missing,
            note: Some("no Mojang runtime for this platform and no system Java found".to_owned()),
            offline_fallback: None,
        }),
    }
}

async fn check_override(
    instance: &Instance,
    required: Option<JavaRequirement>,
    configured: &Path,
) -> JavaCheck {
    match launch::java::probe(configured).await {
        Some(probed) => {
            let mismatch = required
                .as_ref()
                .filter(|req| req.major_version != probed.major_version);
            let (status, note) = match mismatch {
                Some(req) => (
                    CheckStatus::Mismatch,
                    Some(format!(
                        "Java {} is configured, but Minecraft {} requires Java {}",
                        probed.major_version, instance.version, req.major_version
                    )),
                ),
                None => (CheckStatus::Ok, None),
            };
            JavaCheck {
                instance: instance.name.clone(),
                version: instance.version.clone(),
                required,
                source: ResolutionSource::InstanceOverride,
                executable: Some(configured.to_path_buf()),
                detected_version: Some(probed.version),
                detected_major_version: Some(probed.major_version),
                vendor: probed.vendor,
                status,
                note,
                offline_fallback: None,
            }
        }
        None => {
            let reason = if !configured.exists() {
                "configured Java executable does not exist"
            } else {
                "configured Java executable is not a working Java"
            };
            JavaCheck {
                instance: instance.name.clone(),
                version: instance.version.clone(),
                required,
                source: ResolutionSource::InstanceOverride,
                executable: Some(configured.to_path_buf()),
                detected_version: None,
                detected_major_version: None,
                vendor: None,
                status: CheckStatus::Broken,
                note: Some(reason.to_owned()),
                offline_fallback: None,
            }
        }
    }
}

async fn check_managed(
    instance: &Instance,
    req: JavaRequirement,
    managed_exe: PathBuf,
) -> JavaCheck {
    match launch::java::probe(&managed_exe).await {
        Some(probed) => {
            let (status, note) = if probed.major_version == req.major_version {
                (CheckStatus::Ok, None)
            } else {
                (
                    CheckStatus::Mismatch,
                    Some(format!(
                        "Java {} found, but Minecraft {} requires Java {}",
                        probed.major_version, instance.version, req.major_version
                    )),
                )
            };
            JavaCheck {
                instance: instance.name.clone(),
                version: instance.version.clone(),
                source: ResolutionSource::Managed {
                    component: req.component.clone(),
                },
                required: Some(req),
                executable: Some(managed_exe),
                detected_version: Some(probed.version),
                detected_major_version: Some(probed.major_version),
                vendor: probed.vendor,
                status,
                note,
                offline_fallback: None,
            }
        }
        None => JavaCheck {
            instance: instance.name.clone(),
            version: instance.version.clone(),
            source: ResolutionSource::Managed {
                component: req.component.clone(),
            },
            note: Some(format!("run `java install {}` to repair it", req.component)),
            required: Some(req),
            executable: Some(managed_exe),
            detected_version: None,
            detected_major_version: None,
            vendor: None,
            status: CheckStatus::Broken,
            offline_fallback: None,
        },
    }
}

fn legacy_java_version() -> JavaVersion {
    JavaVersion {
        component: LEGACY_RUNTIME_COMPONENT.to_owned(),
        major_version: LEGACY_JAVA_MAJOR_VERSION,
    }
}

fn read_java_meta(path: &Path) -> Option<PartialJavaMeta> {
    let contents = fs::read(path).ok()?;
    serde_json::from_slice(&contents).ok()
}

fn loader_java_override(paths: &Paths, instance: &Instance) -> Option<JavaVersion> {
    let loader = instance.loader.as_ref()?;
    let profile_path = match instance.side {
        Side::Client => paths
            .loader_profile(loader.kind, &instance.version, &loader.version)
            .ok()?,
        Side::Server if !matches!(loader.kind, LoaderKind::Fabric | LoaderKind::Quilt) => paths
            .loader()
            .server_profile(loader.kind, &instance.version, &loader.version)
            .ok()?,
        Side::Server => return None,
    };
    read_java_meta(&profile_path)?.java_version
}

fn cached_component_versions(
    paths: &Paths,
    environment: &Environment<'_>,
) -> BTreeMap<String, (Option<String>, Option<u32>)> {
    let Some(platform) = runtime::platform_name(environment) else {
        return BTreeMap::new();
    };
    let Some(index) = runtime::cached_index(paths) else {
        return BTreeMap::new();
    };
    let Some(components) = index.platforms.get(platform) else {
        return BTreeMap::new();
    };
    components
        .iter()
        .filter_map(|(component, releases)| {
            let version = releases.first()?.version.as_ref()?;
            Some((
                component.clone(),
                (
                    Some(version.name.clone()),
                    RuntimeVersion::major_version(version),
                ),
            ))
        })
        .collect()
}

fn dir_size(directory: &Path) -> Result<u64> {
    let listing = match fs::read_dir(directory) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(0),
        Err(source) => return Err(Error::io(directory, source)),
    };

    let mut total = 0u64;
    for entry in listing {
        let entry = entry.map_err(|source| Error::io(directory, source))?;
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        if file_type.is_symlink() {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            total = total.saturating_add(dir_size(&path)?);
        } else if file_type.is_file() {
            total = total.saturating_add(
                entry
                    .metadata()
                    .map_err(|source| Error::io(&path, source))?
                    .len(),
            );
        }
    }

    Ok(total)
}
