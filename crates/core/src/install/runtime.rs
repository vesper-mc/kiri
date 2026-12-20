use std::{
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
    runtime::{RuntimeEntry, RuntimeIndex, RuntimeManifest},
};
use kiri_net::{
    cache,
    download::{Download, download_all, read_or_download},
    event::EventSender,
};

use crate::{
    error::{Error, Result},
    paths::Paths,
};

const INDEX_URL: &str = "https://launchermeta.mojang.com/v1/products/java-runtime/2ec0cc96c44e5a76b9c8b7c39df7210883d12871/all.json";
const INDEX_FILE: &str = "java_runtime_index.json";
const INDEX_MAX_AGE: Duration = Duration::from_secs(60 * 60);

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
        tokio::task::spawn_blocking(move || materialize(&manifest, &root, &cancelled)).await??;
        DropGuard::dismiss(guard);
        Ok(java)
    }

    pub fn find_installed(&self, component: &str) -> Result<Option<PathBuf>> {
        kiri_fs::safe_segment(component)?;
        let root = self.paths.runtime(component);
        if !root.is_dir() {
            return Ok(None);
        }

        let manifest_path = self.paths.runtime_manifest(component);
        if let Ok(bytes) = fs::read(manifest_path)
            && let Ok(manifest) = serde_json::from_slice::<RuntimeManifest>(&bytes)
            && let Some(Ok(java)) = find_java(&manifest, &root, &self.environment)
            && java.is_file()
        {
            return Ok(Some(java));
        }

        Ok(installed_java_candidates(&self.environment)
            .iter()
            .map(|relative| root.join(relative))
            .find(|candidate| candidate.is_file()))
    }

    async fn fetch_manifest(&self, component: &str) -> Result<RuntimeManifest> {
        let index: RuntimeIndex = cache::load_or_fetch(
            self.client,
            self.index_url,
            &self.paths.cache().join(INDEX_FILE),
            INDEX_MAX_AGE,
        )
        .await?;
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

fn platform_name(environment: &Environment<'_>) -> Option<&'static str> {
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
