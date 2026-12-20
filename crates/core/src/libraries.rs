use std::{borrow::Cow, collections::HashSet, path::PathBuf};

use kiri_meta::version::{Library, LibraryArtifact, Version};

use crate::{
    download::Download,
    error::Result,
    maven::{self, MavenCoordinate},
    paths::Paths,
    rules::{self, Environment},
};

const DEFAULT_MAVEN_URL: &str = "https://libraries.minecraft.net/";

#[derive(Clone, Debug)]
pub struct ResolvedLibrary<'a> {
    pub path: PathBuf,
    pub download: Option<Download<'a>>,
}

pub fn applicable<'a>(
    version: &'a Version,
    environment: &Environment,
) -> impl Iterator<Item = &'a Library> {
    version
        .libraries
        .iter()
        .filter(|library| is_applicable(library, environment))
}

pub fn is_applicable(library: &Library, environment: &Environment) -> bool {
    library.clientreq != Some(false) && rules::allows(&library.rules, environment)
}

/// The classifier jar holding the native libraries of an old-style library, if it has one.
pub fn native_artifact<'a>(
    library: &'a Library,
    environment: &Environment,
) -> Option<&'a LibraryArtifact> {
    let address_width = if environment.arch == "x86" {
        "32"
    } else {
        "64"
    };
    let classifier = library
        .natives
        .get(environment.os)?
        .replace("${arch}", address_width);
    library.downloads.as_ref()?.classifiers.get(&classifier)
}

pub fn main_artifact(library: &Library) -> Option<&LibraryArtifact> {
    library.downloads.as_ref()?.artifact.as_ref()
}

pub fn artifacts<'a>(
    library: &'a Library,
    environment: &Environment,
) -> impl Iterator<Item = &'a LibraryArtifact> {
    main_artifact(library)
        .into_iter()
        .chain(native_artifact(library, environment))
}

pub fn resolve_main<'a>(
    library: &'a Library,
    paths: &Paths,
) -> Result<Option<ResolvedLibrary<'a>>> {
    if let Some(downloads) = &library.downloads {
        let Some(artifact) = &downloads.artifact else {
            return Ok(None);
        };
        let path = paths.safe_library(&artifact.path)?;
        let download = (!artifact.download.url.is_empty()).then(|| Download {
            url: Cow::Borrowed(&artifact.download.url),
            path: path.clone(),
            sha1: Some(&artifact.download.sha1),
            size: Some(artifact.download.size),
        });
        return Ok(Some(ResolvedLibrary { path, download }));
    }

    let coordinate = MavenCoordinate::parse(&library.name)?;
    let path = paths.safe_library(&coordinate.path())?;
    let base = maven::normalize_repository_url(library.url.as_deref().unwrap_or(DEFAULT_MAVEN_URL));
    let url = coordinate.url(&base);
    Ok(Some(ResolvedLibrary {
        path: path.clone(),
        download: Some(Download {
            url: Cow::Owned(url),
            path,
            sha1: library.sha1.as_deref(),
            size: library.size,
        }),
    }))
}

pub fn resolve_downloads<'a>(
    libraries: &'a [Library],
    environment: &Environment,
    paths: &Paths,
) -> Result<Vec<Download<'a>>> {
    let mut downloads = Vec::new();
    for library in libraries
        .iter()
        .filter(|library| is_applicable(library, environment))
    {
        if let Some(resolved) = resolve_main(library, paths)?
            && let Some(download) = resolved.download
        {
            downloads.push(download);
        }

        if let Some(native) = native_artifact(library, environment) {
            downloads.push(Download {
                url: Cow::Borrowed(&native.download.url),
                path: paths.safe_library(&native.path)?,
                sha1: Some(&native.download.sha1),
                size: Some(native.download.size),
            });
        }
    }

    Ok(downloads)
}

/// Deduplicates by Maven coordinate key (group, artifact, classifier, ext), keeping the first.
pub fn classpath(version: &Version, environment: &Environment, paths: &Paths) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for library in applicable(version, environment) {
        let Some(path) = classpath_path(library, paths) else {
            continue;
        };
        let key = MavenCoordinate::parse(&library.name).map_or_else(
            |_| path.to_string_lossy().into_owned(),
            |coordinate| {
                let (group, artifact, classifier, extension) = coordinate.key();
                format!(
                    "{group}:{artifact}:{}:{extension}",
                    classifier.unwrap_or_default()
                )
            },
        );
        if seen.insert(key) {
            entries.push(path);
        }
    }

    entries
}

fn classpath_path(library: &Library, paths: &Paths) -> Option<PathBuf> {
    if let Some(artifact) = main_artifact(library) {
        return paths.safe_library(&artifact.path).ok();
    }

    if library.downloads.is_some() {
        return None;
    }

    let coordinate = MavenCoordinate::parse(&library.name).ok()?;
    paths.safe_library(&coordinate.path()).ok()
}
