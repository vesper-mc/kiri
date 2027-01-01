use std::{
    borrow::Cow,
    fs::{self, File},
    io::{self, Read, Write},
    mem::DropGuard,
    path::{Path, PathBuf},
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use kiri_fs::FileLock;
use kiri_meta::{
    nbt::{Compound, Document, Tag, Text},
    side::Side,
};
use kiri_registry::nameable::compare_names;

use crate::{
    archive::{
        ArchiveEntries, collect_directory, extract_archive_entries, open_archive,
        validate_archive_entries, write_archive,
    },
    backup::require_instance_dir,
    dedicated_server::properties::Properties,
    error::{Error, Result},
    game_lock::require_stopped,
    instance::{Instance, InstanceId},
    paths::Paths,
};

const LEVEL_FILE: &str = "level.dat";
const DEFAULT_SERVER_WORLD: &str = "world";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct World {
    pub directory: String,
    pub name: String,
}

pub(crate) fn is_world_dir(side: Side, path: &Path) -> bool {
    match side {
        Side::Client => path.is_dir(),
        Side::Server => path.join(LEVEL_FILE).is_file(),
    }
}

pub fn list(paths: &Paths, id: &InstanceId, side: Side) -> Result<Vec<World>> {
    let worlds_dir = paths.instance_worlds_dir(id, side);
    let worlds = directories(paths, id, side)?
        .into_iter()
        .map(|directory| describe(&worlds_dir, directory))
        .collect();
    Ok(worlds)
}

/// Accepts the directory name or, when only one world has it, the name shown in the game.
pub fn find(paths: &Paths, id: &InstanceId, side: Side, world: &str) -> Result<World> {
    let worlds_dir = paths.instance_worlds_dir(id, side);
    if kiri_fs::safe_segment(world)
        .is_ok_and(|directory| is_world_dir(side, &worlds_dir.join(directory)))
    {
        return Ok(describe(&worlds_dir, world.to_owned()));
    }

    let mut matching = list(paths, id, side)?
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

        let directory = target_directory(paths, instance, name, || file_stem(source));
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
    let directory = target_directory(paths, instance, name, || {
        prefix
            .trim_end_matches('/')
            .rsplit('/')
            .next()
            .filter(|directory| !directory.is_empty())
            .map_or_else(|| file_stem(source), str::to_owned)
    });
    create(paths, instance, &directory, name, |staging| {
        validate_archive_entries(&mut archive, source, staging)?;
        extract_archive_entries(&mut archive, source, &prefix, staging).map(|_| ())
    })
}

pub fn export(paths: &Paths, instance: &Instance, world: &World, output: &Path) -> Result<usize> {
    let _stopped = require_stopped(paths, instance)?;
    let _lock = lock(paths, instance, FileLock::shared)?;
    let worlds_dir = paths.instance_worlds_dir(&instance.id, instance.side);
    let world_dir = worlds_dir.join(&world.directory);
    if !is_world_dir(instance.side, &world_dir) {
        return Err(Error::NotFound {
            what: "world",
            name: world.directory.clone(),
        });
    }

    let mut entries = ArchiveEntries::default();
    collect_directory(&worlds_dir, &world_dir, &mut entries)?;
    write_archive(&worlds_dir, &entries, output)?;
    Ok(entries.files.len())
}

pub fn copy(
    paths: &Paths,
    source: &Instance,
    world: &World,
    target: &Instance,
    name: Option<&str>,
) -> Result<World> {
    let _stopped = require_stopped(paths, source)?;
    let _source_lock = (source.id != target.id)
        .then(|| lock(paths, source, FileLock::shared))
        .transpose()?;
    let from = paths
        .instance_worlds_dir(&source.id, source.side)
        .join(&world.directory);
    if !is_world_dir(source.side, &from) {
        return Err(Error::NotFound {
            what: "world",
            name: world.directory.clone(),
        });
    }

    let directory = target_directory(paths, target, name, || world.directory.clone());
    create(paths, target, &directory, name, |staging| {
        kiri_fs::copy_dir(&from, staging).map_err(|error| Error::io(&from, error))
    })
}

/// Changes the name shown in the game; the directory stays, so backups still belong to the world.
pub fn rename(paths: &Paths, instance: &Instance, world: &World, name: &str) -> Result<()> {
    let _stopped = require_stopped(paths, instance)?;
    let _lock = lock(paths, instance, FileLock::exclusive)?;
    write_name(
        &paths
            .instance_worlds_dir(&instance.id, instance.side)
            .join(&world.directory),
        name,
    )
}

pub fn remove(paths: &Paths, instance: &Instance, world: &World) -> Result<()> {
    let _stopped = require_stopped(paths, instance)?;
    let _lock = lock(paths, instance, FileLock::exclusive)?;
    let worlds_dir = paths.instance_worlds_dir(&instance.id, instance.side);
    let directory = worlds_dir.join(&world.directory);
    if !is_world_dir(instance.side, &directory) {
        return Err(Error::NotFound {
            what: "world",
            name: world.directory.clone(),
        });
    }

    let displaced = kiri_fs::temp_path(
        &worlds_dir.join(format!(".removing.{}", world.directory)),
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
    let worlds_dir = paths.instance_worlds_dir(&instance.id, instance.side);
    let directory = kiri_fs::to_file_name(directory);
    let target = worlds_dir.join(&directory);
    if target.exists() {
        return Err(Error::AlreadyExists {
            what: "world",
            name: directory,
        });
    }

    fs::create_dir_all(&worlds_dir).map_err(|source| Error::io(&worlds_dir, source))?;
    let staging = kiri_fs::temp_path(&worlds_dir.join(format!(".tmp.{directory}")), "dir");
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
    Ok(describe(&worlds_dir, directory))
}

fn server_level_name(paths: &Paths, id: &InstanceId) -> String {
    Properties::load(&paths.instance_server_properties(id))
        .ok()
        .and_then(|properties| properties.get("level-name"))
        .filter(|name| !name.is_empty() && kiri_fs::safe_segment(name).is_ok())
        .unwrap_or_else(|| DEFAULT_SERVER_WORLD.to_owned())
}

fn target_directory(
    paths: &Paths,
    instance: &Instance,
    name: Option<&str>,
    default: impl FnOnce() -> String,
) -> String {
    match (name, instance.side) {
        (Some(name), _) => name.to_owned(),
        (None, Side::Server) => server_level_name(paths, &instance.id),
        (None, Side::Client) => default(),
    }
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

fn directories(paths: &Paths, id: &InstanceId, side: Side) -> Result<Vec<String>> {
    let worlds_dir = paths.instance_worlds_dir(id, side);
    let listing = match fs::read_dir(&worlds_dir) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(worlds_dir, source)),
    };

    let mut worlds = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|source| Error::io(&worlds_dir, source))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(&path, source))?;
        if !file_type.is_dir() {
            continue;
        }

        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with('.') && (side == Side::Client || path.join(LEVEL_FILE).is_file()) {
            worlds.push(name);
        }
    }

    worlds.sort_unstable();
    Ok(worlds)
}
