use std::{
    borrow::Cow,
    collections::HashSet,
    error, fmt,
    path::{Path, PathBuf},
};

use kiri_fs::UnsafePath;

use crate::{
    maven::{self, InvalidMavenCoordinate, MavenCoordinate},
    rules::{self, Environment},
    side::Side,
    version::{Library, LibraryArtifact, Version},
};

const DEFAULT_MAVEN_URL: &str = "https://libraries.minecraft.net/";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryError {
    UnsafePath(UnsafePath),
    InvalidMavenCoordinate(InvalidMavenCoordinate),
}

impl fmt::Display for LibraryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsafePath(error) => error.fmt(f),
            Self::InvalidMavenCoordinate(error) => error.fmt(f),
        }
    }
}

impl error::Error for LibraryError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            Self::UnsafePath(error) => Some(error),
            Self::InvalidMavenCoordinate(error) => Some(error),
        }
    }
}

impl From<UnsafePath> for LibraryError {
    fn from(error: UnsafePath) -> Self {
        Self::UnsafePath(error)
    }
}

impl From<InvalidMavenCoordinate> for LibraryError {
    fn from(error: InvalidMavenCoordinate) -> Self {
        Self::InvalidMavenCoordinate(error)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LibraryDownload<'a> {
    pub url: Cow<'a, str>,
    pub path: PathBuf,
    pub sha1: Option<&'a str>,
    pub size: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedLibrary<'a> {
    pub path: PathBuf,
    pub download: Option<LibraryDownload<'a>>,
}

pub fn applicable<'a>(
    version: &'a Version,
    environment: &Environment<'_>,
) -> impl Iterator<Item = &'a Library> {
    version
        .libraries
        .iter()
        .filter(|library| is_applicable(library, environment))
}

pub fn is_applicable(library: &Library, environment: &Environment) -> bool {
    is_applicable_for_side(library, environment, Side::Client)
}

pub fn is_applicable_for_side(library: &Library, environment: &Environment, side: Side) -> bool {
    let required = match side {
        Side::Client => library.clientreq,
        Side::Server => library.serverreq,
    };
    required != Some(false) && rules::allows(&library.rules, environment)
}

pub fn native_artifact<'a>(
    library: &'a Library,
    environment: &Environment<'_>,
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
    environment: &Environment<'_>,
) -> impl Iterator<Item = &'a LibraryArtifact> {
    main_artifact(library)
        .into_iter()
        .chain(native_artifact(library, environment))
}

pub fn resolve_main<'a>(
    library: &'a Library,
    libraries_dir: &Path,
) -> Result<Option<ResolvedLibrary<'a>>, LibraryError> {
    if let Some(downloads) = &library.downloads {
        let Some(artifact) = &downloads.artifact else {
            return Ok(None);
        };
        let path = kiri_fs::safe_join(libraries_dir, &artifact.path)?;
        let download = (!artifact.download.url.is_empty()).then(|| LibraryDownload {
            url: Cow::Borrowed(&artifact.download.url),
            path: path.clone(),
            sha1: Some(&artifact.download.sha1),
            size: Some(artifact.download.size),
        });
        return Ok(Some(ResolvedLibrary { path, download }));
    }

    let coordinate = MavenCoordinate::parse(&library.name)?;
    let path = kiri_fs::safe_join(libraries_dir, &coordinate.path())?;
    let base = maven::normalize_repository_url(library.url.as_deref().unwrap_or(DEFAULT_MAVEN_URL));
    let url = coordinate.url(&base);
    Ok(Some(ResolvedLibrary {
        path: path.clone(),
        download: Some(LibraryDownload {
            url: Cow::Owned(url),
            path,
            sha1: library.sha1.as_deref(),
            size: library.size,
        }),
    }))
}

pub fn resolve_downloads<'a>(
    libraries: &'a [Library],
    environment: &Environment<'_>,
    libraries_dir: &Path,
) -> Result<Vec<LibraryDownload<'a>>, LibraryError> {
    resolve_downloads_for_side(libraries, environment, libraries_dir, Side::Client)
}

pub fn resolve_downloads_for_side<'a>(
    libraries: &'a [Library],
    environment: &Environment<'_>,
    libraries_dir: &Path,
    side: Side,
) -> Result<Vec<LibraryDownload<'a>>, LibraryError> {
    let mut downloads = Vec::new();
    for library in libraries
        .iter()
        .filter(|library| is_applicable_for_side(library, environment, side))
    {
        if let Some(resolved) = resolve_main(library, libraries_dir)?
            && let Some(download) = resolved.download
        {
            downloads.push(download);
        }

        if side.is_client()
            && let Some(native) = native_artifact(library, environment)
        {
            downloads.push(LibraryDownload {
                url: Cow::Borrowed(&native.download.url),
                path: kiri_fs::safe_join(libraries_dir, &native.path)?,
                sha1: Some(&native.download.sha1),
                size: Some(native.download.size),
            });
        }
    }

    Ok(downloads)
}

/// Deduplicates by Maven coordinate key (group, artifact, classifier, ext), keeping the first.
pub fn classpath(
    libraries: &[Library],
    environment: &Environment<'_>,
    libraries_dir: &Path,
) -> Vec<PathBuf> {
    classpath_for_side(libraries, environment, libraries_dir, Side::Client)
}

pub fn classpath_for_side(
    libraries: &[Library],
    environment: &Environment<'_>,
    libraries_dir: &Path,
    side: Side,
) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for library in libraries
        .iter()
        .filter(|library| is_applicable_for_side(library, environment, side))
    {
        let Some(path) = classpath_path(library, libraries_dir) else {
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

fn classpath_path(library: &Library, libraries_dir: &Path) -> Option<PathBuf> {
    if let Some(artifact) = main_artifact(library) {
        return kiri_fs::safe_join(libraries_dir, &artifact.path).ok();
    }

    if library.downloads.is_some() {
        return None;
    }

    let coordinate = MavenCoordinate::parse(&library.name).ok()?;
    kiri_fs::safe_join(libraries_dir, &coordinate.path()).ok()
}
