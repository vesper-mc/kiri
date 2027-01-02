use std::{
    cmp::Reverse,
    fs, io,
    mem::DropGuard,
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use kiri_meta::{
    rules::Environment,
    runtime::{RuntimeEntry, RuntimeIndex, RuntimeManifest, RuntimeVersion},
};
use kiri_net::{
    cache,
    download::{Download, download_all, read_or_download},
    event::EventSender,
};

use crate::{
    error::{Error, Result},
    game_lock::hold_runtimes,
    paths::Paths,
};

pub const LEGACY_RUNTIME_COMPONENT: &str = "jre-legacy";
pub const LEGACY_JAVA_MAJOR_VERSION: u32 = 8;

const INDEX_URL: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const INDEX_MAX_AGE: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AvailableRuntime {
    pub component: String,
    pub version: Option<String>,
    pub major_version: Option<u32>,
    pub released: Option<String>,
    pub installed: bool,
}

pub async fn fetch_index(client: &reqwest::Client, paths: &Paths) -> Result<RuntimeIndex> {
    fetch_index_from(client, paths, INDEX_URL).await
}

pub async fn fetch_index_from(
    client: &reqwest::Client,
    paths: &Paths,
    url: &str,
) -> Result<RuntimeIndex> {
    Ok(cache::load_or_fetch(client, url, &paths.runtime_index_cache(), INDEX_MAX_AGE).await?)
}

/// Whatever the cache holds, however old; `None` when there is no readable cache.
pub fn cached_index(paths: &Paths) -> Option<RuntimeIndex> {
    let contents = fs::read(paths.runtime_index_cache()).ok()?;
    serde_json::from_slice(&contents).ok()
}

pub fn installed_components(paths: &Paths) -> Result<Vec<String>> {
    let directory = paths.runtimes();
    let listing = match fs::read_dir(&directory) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(directory, source)),
    };

    let mut components = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|source| Error::io(&directory, source))?;
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        if !file_type.is_dir() {
            continue;
        }

        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with('.') {
            components.push(name);
        }
    }

    components.sort_unstable();
    Ok(components)
}

pub fn find_installed_in(
    paths: &Paths,
    environment: &Environment<'_>,
    component: &str,
) -> Result<Option<PathBuf>> {
    kiri_fs::safe_segment(component)?;
    let root = paths.runtime(component);
    if !root.is_dir() {
        return Ok(None);
    }

    let manifest_path = paths.runtime_manifest(component);
    if let Ok(bytes) = fs::read(manifest_path)
        && let Ok(manifest) = serde_json::from_slice::<RuntimeManifest>(&bytes)
        && let Some(Ok(java)) = find_java(&manifest, &root, environment)
        && java.is_file()
    {
        return Ok(Some(java));
    }

    Ok(installed_java_candidates(environment)
        .iter()
        .map(|relative| root.join(relative))
        .find(|candidate| candidate.is_file()))
}

pub fn available_in(
    index: &RuntimeIndex,
    paths: &Paths,
    environment: &Environment<'_>,
) -> Result<Vec<AvailableRuntime>> {
    let Some(components) =
        platform_name(environment).and_then(|platform| index.platforms.get(platform))
    else {
        return Ok(Vec::new());
    };

    let mut runtimes = Vec::new();
    for (component, releases) in components {
        let Some(release) = releases.first() else {
            continue;
        };
        let major_version = release
            .version
            .as_ref()
            .and_then(RuntimeVersion::major_version);
        let version = release.version.as_ref().map(|version| version.name.clone());
        let released = release
            .version
            .as_ref()
            .and_then(|version| version.released.clone());
        let installed = find_installed_in(paths, environment, component)?.is_some();
        runtimes.push(AvailableRuntime {
            component: component.clone(),
            version,
            major_version,
            released,
            installed,
        });
    }

    runtimes.sort_by(|left, right| {
        (Reverse(left.major_version.unwrap_or(0)), &left.component)
            .cmp(&(Reverse(right.major_version.unwrap_or(0)), &right.component))
    });
    Ok(runtimes)
}

pub fn resolve_component(
    index: &RuntimeIndex,
    environment: &Environment<'_>,
    target: &str,
) -> Result<String> {
    if let Ok(major) = target.parse::<u32>() {
        if major == 0 {
            return Err(Error::RuntimeUnavailable {
                component: format!("Java {target}"),
                os: environment.os,
                arch: environment.arch,
            });
        }

        let best = platform_name(environment)
            .and_then(|platform| index.platforms.get(platform))
            .and_then(|components| {
                components
                    .iter()
                    .filter_map(|(component, releases)| {
                        let release = releases.first()?;
                        let version = release.version.as_ref()?;
                        (version.major_version() == Some(major)).then_some((
                            !component.ends_with("-snapshot"),
                            version.released.as_deref().unwrap_or(""),
                            component.as_str(),
                        ))
                    })
                    .max()
                    .map(|(_, _, component)| component.to_owned())
            });
        return best.ok_or_else(|| Error::RuntimeUnavailable {
            component: format!("Java {major}"),
            os: environment.os,
            arch: environment.arch,
        });
    }

    kiri_fs::safe_segment(target)?;
    let exists = platform_name(environment)
        .and_then(|platform| index.platforms.get(platform))
        .and_then(|components| components.get(target))
        .is_some_and(|releases| !releases.is_empty());
    if exists {
        Ok(target.to_owned())
    } else {
        Err(Error::RuntimeUnavailable {
            component: target.to_owned(),
            os: environment.os,
            arch: environment.arch,
        })
    }
}

pub struct RuntimeInstaller<'a> {
    client: &'a reqwest::Client,
    paths: &'a Paths,
    events: &'a EventSender,
    environment: Environment<'static>,
    index_url: &'a str,
}

impl<'a> RuntimeInstaller<'a> {
    pub fn new(client: &'a reqwest::Client, paths: &'a Paths, events: &'a EventSender) -> Self {
        Self {
            client,
            paths,
            events,
            environment: Environment::host(),
            index_url: INDEX_URL,
        }
    }

    pub fn with_index_url(self, index_url: &'a str) -> Self {
        Self { index_url, ..self }
    }

    pub fn with_environment(self, environment: Environment<'static>) -> Self {
        Self {
            environment,
            ..self
        }
    }

    pub async fn install(&self, component: &str) -> Result<PathBuf> {
        kiri_fs::safe_segment(component)?;
        let paths = self.paths.clone();
        let runtimes = tokio::task::spawn_blocking(move || hold_runtimes(&paths)).await??;
        let manifest = self.fetch_manifest(component).await?;
        let root = self.paths.runtime(component);
        let java =
            find_java(&manifest, &root, &self.environment).ok_or_else(|| Error::NotFound {
                what: "java executable",
                name: component.to_owned(),
            })??;

        download_all(self.client, &file_downloads(&manifest, &root)?, self.events).await?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let guard = DropGuard::new(Arc::clone(&cancelled), |flag| {
            flag.store(true, Ordering::Relaxed);
        });
        tokio::task::spawn_blocking(move || {
            let _runtimes = runtimes;
            materialize(&manifest, &root, &cancelled)
        })
        .await??;
        DropGuard::dismiss(guard);
        Ok(java)
    }

    pub fn find_installed(&self, component: &str) -> Result<Option<PathBuf>> {
        find_installed_in(self.paths, &self.environment, component)
    }

    pub async fn available(&self) -> Result<Vec<AvailableRuntime>> {
        let index = fetch_index_from(self.client, self.paths, self.index_url).await?;
        available_in(&index, self.paths, &self.environment)
    }

    async fn fetch_manifest(&self, component: &str) -> Result<RuntimeManifest> {
        let index = fetch_index_from(self.client, self.paths, self.index_url).await?;
        let release = platform_name(&self.environment)
            .and_then(|platform| index.platforms.get(platform))
            .and_then(|components| components.get(component))
            .and_then(|releases| releases.first())
            .ok_or_else(|| Error::RuntimeUnavailable {
                component: component.to_owned(),
                os: self.environment.os,
                arch: self.environment.arch,
            })?;

        let manifest = read_or_download(
            self.client,
            &release.manifest.url,
            &release.manifest.sha1,
            &self.paths.runtime_manifest(component),
            self.events,
        )
        .await?;
        Ok(serde_json::from_slice(&manifest)?)
    }
}

pub fn platform_name(environment: &Environment<'_>) -> Option<&'static str> {
    match (environment.os, environment.arch) {
        ("linux", "x86_64") => Some("linux"),
        ("linux", "x86") => Some("linux-i386"),
        ("osx", "x86_64") => Some("mac-os"),
        ("osx", "arm64") => Some("mac-os-arm64"),
        ("windows", "x86_64") => Some("windows-x64"),
        ("windows", "arm64") => Some("windows-arm64"),
        ("windows", "x86") => Some("windows-x86"),
        _ => None,
    }
}

fn safe_join(root: &Path, relative: &str) -> Result<PathBuf> {
    kiri_fs::safe_join(root, relative).map_err(|_| Error::InvalidRuntimePath {
        path: relative.to_owned(),
    })
}

fn validate_link_target(relative: &str, target: &str) -> Result<()> {
    let invalid = || Error::InvalidRuntimePath {
        path: target.to_owned(),
    };
    if target.is_empty() || target.contains(['\\', '\0']) {
        return Err(invalid());
    }

    let target_path = Path::new(target);
    if target_path.is_absolute() {
        return Err(invalid());
    }

    let mut depth = Path::new(relative)
        .parent()
        .map(|parent| {
            parent
                .components()
                .filter(|component| matches!(component, Component::Normal(_)))
                .count()
        })
        .unwrap_or(0);
    for component in target_path.components() {
        match component {
            Component::CurDir => {}
            Component::Normal(_) => depth += 1,
            Component::ParentDir => {
                if depth == 0 {
                    return Err(invalid());
                }

                depth -= 1;
            }
            Component::RootDir | Component::Prefix(_) => return Err(invalid()),
        }
    }

    Ok(())
}

fn installed_java_candidates(environment: &Environment<'_>) -> &'static [&'static str] {
    match environment.os {
        "windows" => &["bin/java.exe"],
        "osx" => &["jre.bundle/Contents/Home/bin/java", "bin/java"],
        _ => &["bin/java"],
    }
}

fn find_java(
    manifest: &RuntimeManifest,
    root: &Path,
    environment: &Environment<'_>,
) -> Option<Result<PathBuf>> {
    let file_name = if environment.os == "windows" {
        "bin/java.exe"
    } else {
        "bin/java"
    };
    manifest
        .files
        .keys()
        .find(|relative| {
            relative
                .strip_suffix(file_name)
                .is_some_and(|parent| parent.is_empty() || parent.ends_with('/'))
        })
        .map(|relative| safe_join(root, relative))
}

fn file_downloads<'m>(manifest: &'m RuntimeManifest, root: &Path) -> Result<Vec<Download<'m>>> {
    manifest
        .files
        .iter()
        .filter_map(|(relative, entry)| match entry {
            RuntimeEntry::File { downloads, .. } => Some((relative, &downloads.raw)),
            _ => None,
        })
        .map(|(relative, raw)| {
            Ok(Download {
                url: (&raw.url).into(),
                path: safe_join(root, relative)?,
                sha1: Some(&raw.sha1),
                size: Some(raw.size),
            })
        })
        .collect()
}

fn materialize(manifest: &RuntimeManifest, root: &Path, cancelled: &AtomicBool) -> Result<()> {
    manifest.files.iter().try_for_each(|(relative, entry)| {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::io(
                root,
                io::Error::new(io::ErrorKind::Interrupted, "cancelled"),
            ));
        }

        let path = safe_join(root, relative)?;
        let io_error = |source| Error::io(&path, source);
        match entry {
            RuntimeEntry::Directory => fs::create_dir_all(&path).map_err(io_error),
            RuntimeEntry::File {
                executable: true, ..
            } => make_executable(&path).map_err(io_error),
            RuntimeEntry::File { .. } => Ok(()),
            RuntimeEntry::Link { target } => {
                validate_link_target(relative, target)?;
                if let Some(parent) = path.parent() {
                    fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
                }

                link(target, &path).map_err(io_error)
            }
        }
    })
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;

    let mut permissions = fs::metadata(path)?.permissions();
    permissions.set_mode(permissions.mode() | 0o111);
    fs::set_permissions(path, permissions)
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

#[cfg(unix)]
fn link(target: &str, path: &Path) -> io::Result<()> {
    kiri_fs::replace_symlink(target, path)
}

#[cfg(not(unix))]
fn link(_target: &str, _path: &Path) -> io::Result<()> {
    Ok(())
}
