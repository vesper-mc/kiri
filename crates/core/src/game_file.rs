use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::SystemTime,
};

use flate2::read::GzDecoder;

use crate::error::{Error, Result};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GameFileKind {
    Log,
    CrashReport,
    Screenshot,
}

impl GameFileKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Log => "log",
            Self::CrashReport => "crash report",
            Self::Screenshot => "screenshot",
        }
    }

    pub fn directory(self) -> &'static str {
        match self {
            Self::Log => "logs",
            Self::CrashReport => "crash-reports",
            Self::Screenshot => "screenshots",
        }
    }

    fn extensions(self) -> &'static [&'static str] {
        match self {
            Self::Log => &["log", "gz"],
            Self::CrashReport => &["txt"],
            Self::Screenshot => &["png"],
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GameFile {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
    pub modified: SystemTime,
}

/// Newest first.
pub fn list(game_dir: &Path, kind: GameFileKind) -> Result<Vec<GameFile>> {
    let directory = game_dir.join(kind.directory());
    let listing = match fs::read_dir(&directory) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(directory, source)),
    };

    let mut files = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|source| Error::io(&directory, source))?;
        let path = entry.path();
        let is_wanted = path
            .extension()
            .is_some_and(|extension| kind.extensions().iter().any(|wanted| extension == *wanted));
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !is_wanted {
            continue;
        }

        let metadata = entry
            .metadata()
            .map_err(|source| Error::io(&path, source))?;
        files.push(GameFile {
            name,
            size: metadata.len(),
            modified: metadata
                .modified()
                .map_err(|source| Error::io(&path, source))?,
            path,
        });
    }

    files.sort_by(|left, right| (right.modified, &right.name).cmp(&(left.modified, &left.name)));
    Ok(files)
}

/// Without a name, the newest file.
pub fn find(game_dir: &Path, kind: GameFileKind, name: Option<&str>) -> Result<GameFile> {
    list(game_dir, kind)?
        .into_iter()
        .find(|file| name.is_none_or(|name| file.name == name))
        .ok_or_else(|| Error::NotFound {
            what: kind.name(),
            name: name.unwrap_or("none written yet").to_owned(),
        })
}

pub fn read_text(file: &GameFile) -> Result<String> {
    let mut bytes = Vec::new();
    let mut input = File::open(&file.path).map_err(|source| Error::io(&file.path, source))?;
    let read = if file
        .path
        .extension()
        .is_some_and(|extension| extension == "gz")
    {
        GzDecoder::new(input).read_to_end(&mut bytes)
    } else {
        input.read_to_end(&mut bytes)
    };
    read.map_err(|source| Error::io(&file.path, source))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
