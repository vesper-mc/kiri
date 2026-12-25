use std::{
    borrow::Cow,
    fs::{self, File},
    io::{self, Read, Write},
    mem::DropGuard,
    path::{Path, PathBuf},
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use kiri_fs::FileLock;
use kiri_meta::nbt::{Compound, Document, Tag, Text};
use kiri_registry::nameable::compare_names;

use crate::{
    archive::{
        ArchiveEntries, collect_directory, extract_archive_entries, open_archive,
        validate_archive_entries, write_archive,
    },
    backup::require_instance_dir,
    error::{Error, Result},
    game_lock::require_stopped,
    instance::{Instance, InstanceId},
    paths::Paths,
};

const LEVEL_FILE: &str = "level.dat";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct World {
    pub directory: String,
    pub name: String,
}

pub fn list(paths: &Paths, id: &InstanceId) -> Result<Vec<World>> {
    let saves_dir = paths.instance_saves_dir(id);
    let worlds = directories(paths, id)?
        .into_iter()
        .map(|directory| describe(&saves_dir, directory))
        .collect();
    Ok(worlds)
}

/// Accepts the directory name or, when only one world has it, the name shown in the game.
pub fn find(paths: &Paths, id: &InstanceId, world: &str) -> Result<World> {
    let saves_dir = paths.instance_saves_dir(id);
    if kiri_fs::safe_segment(world).is_ok_and(|directory| saves_dir.join(directory).is_dir()) {
        return Ok(describe(&saves_dir, world.to_owned()));
    }

    let mut matching = list(paths, id)?
        .into_iter()
        .filter(|candidate| compare_names(&candidate.name, world).is_eq());
    match (matching.next(), matching.next()) {
        (Some(found), None) => Ok(found),
        (Some(_), Some(_)) => Err(Error::AmbiguousWorld {
            name: world.to_owned(),
        }),
        (None, _) => Err(Error::NotFound {
            what: "world",
            name: world.to_owned(),
        }),
    }
}

/// `source` is a world directory or a zip file that contains one.
pub fn import(
    paths: &Paths,
    instance: &Instance,
    source: &Path,
    name: Option<&str>,
) -> Result<World> {
    if source.is_dir() {
        if !source.join(LEVEL_FILE).is_file() {
            return Err(Error::NotAWorld {
                path: source.to_path_buf(),
            });
        }

        let directory = name.map_or_else(|| file_stem(source), str::to_owned);
        return create(paths, instance, &directory, name, |staging| {
            kiri_fs::copy_dir(source, staging).map_err(|error| Error::io(source, error))
        });
    }

    let mut archive = open_archive(source, "world archive", &source.to_string_lossy())?;
    let names = archive
        .file_names()
        .collect::<std::result::Result<Vec<_>, _>>()
        .map_err(|error| Error::Zip {
            path: source.to_path_buf(),
            source: error,
        })?;
    let prefix = world_prefix(&names, source)?;
    let directory = name
        .or_else(|| prefix.trim_end_matches('/').rsplit('/').next())
        .filter(|directory| !directory.is_empty())
        .map_or_else(|| file_stem(source), str::to_owned);
    create(paths, instance, &directory, name, |staging| {
        validate_archive_entries(&mut archive, source, staging)?;
        extract_archive_entries(&mut archive, source, &prefix, staging).map(|_| ())
    })
}

pub fn export(paths: &Paths, instance: &Instance, world: &World, output: &Path) -> Result<usize> {
    let _lock = lock(paths, instance, FileLock::shared)?;
    let saves_dir = paths.instance_saves_dir(&instance.id);
    let mut entries = ArchiveEntries::default();
    collect_directory(&saves_dir, &saves_dir.join(&world.directory), &mut entries)?;
    write_archive(&saves_dir, &entries, output)?;
    Ok(entries.files.len())
}

pub fn copy(
    paths: &Paths,
    source: &Instance,
    world: &World,
    target: &Instance,
    name: Option<&str>,
) -> Result<World> {
    let from = paths.instance_saves_dir(&source.id).join(&world.directory);
    let directory = name.unwrap_or(&world.directory);
    create(paths, target, directory, name, |staging| {
        kiri_fs::copy_dir(&from, staging).map_err(|error| Error::io(&from, error))
    })
}

/// Changes the name shown in the game; the directory stays, so backups still belong to the world.
pub fn rename(paths: &Paths, instance: &Instance, world: &World, name: &str) -> Result<()> {
    let _stopped = require_stopped(paths, instance)?;
    let _lock = lock(paths, instance, FileLock::exclusive)?;
    write_name(
        &paths
            .instance_saves_dir(&instance.id)
            .join(&world.directory),
        name,
    )
}

pub fn remove(paths: &Paths, instance: &Instance, world: &World) -> Result<()> {
    let _stopped = require_stopped(paths, instance)?;
    let _lock = lock(paths, instance, FileLock::exclusive)?;
    let saves_dir = paths.instance_saves_dir(&instance.id);
    let directory = saves_dir.join(&world.directory);
    let displaced = kiri_fs::temp_path(
        &saves_dir.join(format!(".removing.{}", world.directory)),
        "dir",
    );
    fs::rename(&directory, &displaced).map_err(|source| Error::io(&directory, source))?;
    fs::remove_dir_all(&displaced).map_err(|source| Error::io(displaced, source))
}

fn create(
    paths: &Paths,
    instance: &Instance,
    directory: &str,
    name: Option<&str>,
    fill: impl FnOnce(&Path) -> Result<()>,
) -> Result<World> {
    let _lock = lock(paths, instance, FileLock::exclusive)?;
    let saves_dir = paths.instance_saves_dir(&instance.id);
    let directory = kiri_fs::to_file_name(directory);
    let target = saves_dir.join(&directory);
    if target.exists() {
        return Err(Error::AlreadyExists {
            what: "world",
            name: directory,
        });
    }

    fs::create_dir_all(&saves_dir).map_err(|source| Error::io(&saves_dir, source))?;
    let staging = kiri_fs::temp_path(&saves_dir.join(format!(".tmp.{directory}")), "dir");
    fs::create_dir(&staging).map_err(|source| Error::io(&staging, source))?;
    let guard = DropGuard::new(staging, |dir| {
        let _ = fs::remove_dir_all(dir);
    });
    fill(&guard)?;
    if let Some(name) = name {
        write_name(&guard, name)?;
    }

    fs::rename(&*guard, &target).map_err(|source| Error::io(&target, source))?;
    DropGuard::dismiss(guard);
    let _ = kiri_fs::sync_parent_dir(&target);
    Ok(describe(&saves_dir, directory))
}

fn lock(
    paths: &Paths,
    instance: &Instance,
    lock: fn(PathBuf) -> io::Result<FileLock>,
) -> Result<FileLock> {
    let path = require_instance_dir(paths, instance)?.join(".lock");
    lock(path.clone()).map_err(|source| Error::io(path, source))
}

fn file_stem(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().into_owned())
        .unwrap_or_default()
}

fn world_prefix(names: &[Cow<'_, str>], archive: &Path) -> Result<String> {
    let mut prefixes: Vec<&str> = names
        .iter()
        .filter_map(|name| name.strip_suffix(LEVEL_FILE))
        .filter(|prefix| prefix.is_empty() || prefix.ends_with('/'))
        .collect();
    let depth = |prefix: &&str| prefix.matches('/').count();
    prefixes.sort_by_key(depth);
    match prefixes.as_slice() {
        [] => Err(Error::NotAWorld {
            path: archive.to_path_buf(),
        }),
        [first, second, ..] if depth(first) == depth(second) => Err(Error::SeveralWorlds {
            path: archive.to_path_buf(),
        }),
        [first, ..] => Ok((*first).to_owned()),
    }
}

fn describe(saves_dir: &Path, directory: String) -> World {
    let name = read_level(&saves_dir.join(&directory).join(LEVEL_FILE))
        .ok()
        .and_then(|level| {
            let name = level.root.compound("Data")?.string("LevelName")?;
            Some(name.into_owned())
        })
        .unwrap_or_else(|| directory.clone());
    World { directory, name }
}

fn write_name(world_dir: &Path, name: &str) -> Result<()> {
    let path = world_dir.join(LEVEL_FILE);
    let mut level = read_level(&path)?;
    let tag = Tag::String(Text::from(name));
    match level.root.compound_mut("Data") {
        Some(data) => data.insert("LevelName", tag),
        None => {
            let mut data = Compound::default();
            data.insert("LevelName", tag);
            level.root.insert("Data", Tag::Compound(data));
        }
    }

    let bytes = level.to_bytes().map_err(|source| Error::Nbt {
        path: path.clone(),
        source,
    })?;
    let mut encoder = GzEncoder::new(Vec::new(), Compression::default());
    encoder
        .write_all(&bytes)
        .and_then(|()| encoder.finish())
        .and_then(|compressed| kiri_fs::write(&path, compressed))
        .map_err(|source| Error::io(path, source))
}

fn read_level(path: &Path) -> Result<Document> {
    let file = File::open(path).map_err(|source| Error::io(path, source))?;
    let mut bytes = Vec::new();
    GzDecoder::new(file)
        .read_to_end(&mut bytes)
        .map_err(|source| Error::io(path, source))?;
    Document::from_bytes(&bytes).map_err(|source| Error::Nbt {
        path: path.to_path_buf(),
        source,
    })
}

fn directories(paths: &Paths, id: &InstanceId) -> Result<Vec<String>> {
    let saves_dir = paths.instance_saves_dir(id);
    let listing = match fs::read_dir(&saves_dir) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(saves_dir, source)),
    };

    let mut worlds = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|source| Error::io(&saves_dir, source))?;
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
            worlds.push(name);
        }
    }

    worlds.sort_unstable();
    Ok(worlds)
}
