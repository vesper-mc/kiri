use std::{
    fs, io,
    mem::DropGuard,
    path::{Path, PathBuf},
};

use kiri_fs::FileLock;
use serde::{Deserialize, Serialize};

use crate::{
    archive::{
        ArchiveEntries, collect_directory, extract_archive_entries, open_archive,
        validate_archive_entries, write_archive,
    },
    error::{Error, Result},
    game_lock::require_stopped,
    instance::{Instance, InstanceId},
    paths::Paths,
    time::{unix_seconds, utc_timestamp},
    world,
};

pub const CONFIG_FILES: &[&str] = &[
    "options.txt",
    "optionsof.txt",
    "optionsshaders.txt",
    "servers.dat",
    "server.properties",
];
pub const CONFIG_DIRS: &[&str] = &["config", "defaultconfigs"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupEntry {
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldBackupEntry {
    pub world: String,
    pub name: String,
    pub path: PathBuf,
    pub size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemovedInstance {
    pub id: InstanceId,
    pub name: String,
    pub backups: Vec<WorldBackupEntry>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupResult {
    pub name: String,
    pub path: PathBuf,
    pub files: usize,
    pub size: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RestoreResult {
    pub files: usize,
}

pub fn validate_backup_name(name: &str) -> Result<()> {
    if kiri_fs::to_file_name(name) == name {
        Ok(())
    } else {
        Err(Error::InvalidBackupName {
            name: name.to_owned(),
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorldBackup {
    pub world: String,
    pub backup: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceBackup {
    pub worlds: Vec<WorldBackup>,
    pub config: Option<String>,
}

pub fn backup_instance(paths: &Paths, instance: &Instance) -> Result<InstanceBackup> {
    let worlds = world::list(paths, &instance.id, instance.side)?
        .into_iter()
        .map(|world| {
            let backup = backup_world(paths, instance, &world.directory, None)?;
            Ok(WorldBackup {
                world: world.name,
                backup: backup.name,
            })
        })
        .collect::<Result<_>>()?;
    let config = match backup_config(paths, instance, None) {
        Ok(backup) => Some(backup.name),
        Err(Error::NotFound {
            what: "config files",
            ..
        }) => None,
        Err(error) => return Err(error),
    };
    Ok(InstanceBackup { worlds, config })
}

pub fn backup_world(
    paths: &Paths,
    instance: &Instance,
    world: &str,
    name: Option<&str>,
) -> Result<BackupResult> {
    let instance_dir = require_instance_dir(paths, instance)?;
    let world = kiri_fs::safe_segment(world)?;
    let world_dir = paths
        .instance_worlds_dir(&instance.id, instance.side)
        .join(world);
    if !world::is_world_dir(instance.side, &world_dir) {
        return Err(Error::NotFound {
            what: "world",
            name: world.to_owned(),
        });
    }

    let _stopped = require_stopped(paths, instance)?;
    let lock_path = instance_dir.join(".lock");
    let _lock = FileLock::shared(&lock_path).map_err(|source| Error::io(&lock_path, source))?;

    let backup_dir = paths.world_backups_dir(&instance.id, world)?;
    let base_name = utc_timestamp(unix_seconds());
    let (backup_name, output) =
        resolve_backup_target(&backup_dir, name, &base_name, "world backup")?;

    let mut entries = ArchiveEntries::default();
    collect_directory(&world_dir, &world_dir, &mut entries)?;
    write_archive(&world_dir, &entries, &output)?;
    let size = fs::metadata(&output)
        .map_err(|source| Error::io(&output, source))?
        .len();
    Ok(BackupResult {
        name: backup_name,
        path: output,
        files: entries.files.len(),
        size,
    })
}

pub fn list_world_backups(
    paths: &Paths,
    id: &InstanceId,
    world: Option<&str>,
) -> Result<Vec<WorldBackupEntry>> {
    let mut backups = Vec::new();
    match world {
        Some(world) => {
            let world = kiri_fs::safe_segment(world)?;
            let dir = paths.world_backups_dir(id, world)?;
            for entry in list_zip_entries(&dir)? {
                backups.push(WorldBackupEntry {
                    world: world.to_owned(),
                    name: entry.name,
                    path: entry.path,
                    size: entry.size,
                });
            }
        }
        None => {
            let root = paths.instance_world_backups_dir(id);
            let listing = match fs::read_dir(&root) {
                Ok(listing) => listing,
                Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
                Err(source) => return Err(Error::io(root, source)),
            };
            for entry in listing {
                let entry = entry.map_err(|source| Error::io(&root, source))?;
                let file_type = entry
                    .file_type()
                    .map_err(|source| Error::io(entry.path(), source))?;
                if !file_type.is_dir() {
                    continue;
                }

                let Ok(world_name) = entry.file_name().into_string() else {
                    continue;
                };
                if world_name.starts_with('.') {
                    continue;
                }

                for backup in list_zip_entries(&entry.path())? {
                    backups.push(WorldBackupEntry {
                        world: world_name.clone(),
                        name: backup.name,
                        path: backup.path,
                        size: backup.size,
                    });
                }
            }
        }
    }

    backups.sort_by(|left, right| {
        left.world
            .cmp(&right.world)
            .then_with(|| right.name.cmp(&left.name))
    });
    Ok(backups)
}

pub fn restore_world(
    paths: &Paths,
    instance: &Instance,
    world: &str,
    backup: &str,
) -> Result<RestoreResult> {
    let instance_dir = require_instance_dir(paths, instance)?;
    let world = kiri_fs::safe_segment(world)?;
    validate_backup_name(backup)?;

    let archive_path = paths
        .world_backups_dir(&instance.id, world)?
        .join(format!("{backup}.zip"));
    let mut archive = open_archive(&archive_path, "world backup", backup)?;

    let lock_path = instance_dir.join(".lock");
    let _stopped = require_stopped(paths, instance)?;
    let _lock = FileLock::exclusive(&lock_path).map_err(|source| Error::io(&lock_path, source))?;

    let worlds_dir = paths.instance_worlds_dir(&instance.id, instance.side);
    let target_dir = worlds_dir.join(world);
    if target_dir.exists() && !world::is_world_dir(instance.side, &target_dir) {
        return Err(Error::NotAWorld { path: target_dir });
    }

    validate_archive_entries(&mut archive, &archive_path, &target_dir)?;

    fs::create_dir_all(&worlds_dir).map_err(|source| Error::io(&worlds_dir, source))?;
    let staging = kiri_fs::temp_path(&worlds_dir.join(format!(".tmp.{world}")), "dir");
    fs::create_dir(&staging).map_err(|source| Error::io(&staging, source))?;
    let guard = DropGuard::new(staging, |dir| {
        let _ = fs::remove_dir_all(dir);
    });
    let files = extract_archive_entries(&mut archive, &archive_path, "", &guard)?;

    let replaced = if target_dir.exists() {
        let displaced = kiri_fs::temp_path(&worlds_dir.join(format!(".replacing.{world}")), "dir");
        fs::rename(&target_dir, &displaced).map_err(|source| Error::io(&target_dir, source))?;
        Some(displaced)
    } else {
        None
    };

    if let Err(source) = fs::rename(&*guard, &target_dir) {
        if let Some(displaced) = replaced {
            let _ = fs::rename(&displaced, &target_dir);
        }

        return Err(Error::io(target_dir, source));
    }

    DropGuard::dismiss(guard);
    if let Some(displaced) = replaced {
        fs::remove_dir_all(&displaced).map_err(|source| Error::io(&displaced, source))?;
    }

    let _ = kiri_fs::sync_parent_dir(&target_dir);
    Ok(RestoreResult { files })
}

pub fn remove_world_backup(
    paths: &Paths,
    id: &InstanceId,
    world: &str,
    backup: &str,
) -> Result<()> {
    let world = kiri_fs::safe_segment(world)?;
    validate_backup_name(backup)?;
    let backup_dir = paths.world_backups_dir(id, world)?;
    let archive_path = backup_dir.join(format!("{backup}.zip"));
    match fs::remove_file(&archive_path) {
        Ok(()) => {}
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(Error::NotFound {
                what: "world backup",
                name: backup.to_owned(),
            });
        }
        Err(source) => return Err(Error::io(archive_path, source)),
    }

    let _ = fs::remove_dir(&backup_dir);
    Ok(())
}

#[derive(Serialize, Deserialize)]
struct RemovalRecord {
    name: String,
}

pub(crate) fn mark_removed(paths: &Paths, instance: &Instance) -> Result<()> {
    if !paths.instance_world_backups_dir(&instance.id).is_dir() {
        return Ok(());
    }

    let file = paths.removed_instance_json(&instance.id);
    let record = RemovalRecord {
        name: instance.name.clone(),
    };
    kiri_fs::write(&file, serde_json::to_vec_pretty(&record)?)
        .map_err(|source| Error::io(file, source))
}

pub fn list_removed_instances(paths: &Paths) -> Result<Vec<RemovedInstance>> {
    let root = paths.world_backups_root();
    let listing = match fs::read_dir(&root) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(root, source)),
    };
    let ids = listing
        .filter_map(|entry| InstanceId::parse(entry.ok()?.file_name().to_str()?))
        .filter(|id| !paths.instance_dir(id).exists());

    let mut removed = Vec::new();
    for id in ids {
        let backups = list_world_backups(paths, &id, None)?;
        if backups.is_empty() {
            continue;
        }

        let name = fs::read(paths.removed_instance_json(&id))
            .ok()
            .and_then(|contents| serde_json::from_slice::<RemovalRecord>(&contents).ok())
            .map_or_else(|| id.to_string(), |record| record.name);
        removed.push(RemovedInstance { id, name, backups });
    }

    removed.sort_by(|left, right| (&left.name, &left.id).cmp(&(&right.name, &right.id)));
    Ok(removed)
}

pub fn adopt_world_backups(
    paths: &Paths,
    removed: &RemovedInstance,
    instance: &Instance,
) -> Result<usize> {
    require_instance_dir(paths, instance)?;
    for entry in &removed.backups {
        let target_dir = paths.world_backups_dir(&instance.id, &entry.world)?;
        fs::create_dir_all(&target_dir).map_err(|source| Error::io(&target_dir, source))?;
        let (_, target) = resolve_backup_target(&target_dir, None, &entry.name, "world backup")?;
        fs::rename(&entry.path, &target).map_err(|source| Error::io(&entry.path, source))?;
    }

    let _ = fs::remove_file(paths.removed_instance_json(&removed.id));
    for entry in &removed.backups {
        let _ = fs::remove_dir(paths.world_backups_dir(&removed.id, &entry.world)?);
    }

    let _ = fs::remove_dir(paths.instance_world_backups_dir(&removed.id));
    Ok(removed.backups.len())
}

pub fn backup_config(
    paths: &Paths,
    instance: &Instance,
    name: Option<&str>,
) -> Result<BackupResult> {
    let instance_dir = require_instance_dir(paths, instance)?;
    let _stopped = require_stopped(paths, instance)?;
    let lock_path = instance_dir.join(".lock");
    let _lock = FileLock::shared(&lock_path).map_err(|source| Error::io(&lock_path, source))?;

    let game_dir = paths.instance_game_dir(&instance.id);
    let mut entries = ArchiveEntries::default();
    for file_name in CONFIG_FILES {
        let path = game_dir.join(file_name);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_file() {
            entries.files.push((*file_name).to_owned());
        }
    }

    for dir_name in CONFIG_DIRS {
        let dir = game_dir.join(dir_name);
        let Ok(metadata) = fs::symlink_metadata(&dir) else {
            continue;
        };
        if metadata.is_dir() {
            collect_directory(&game_dir, &dir, &mut entries)?;
        }
    }

    if entries.files.is_empty() && entries.empty_dirs.is_empty() {
        return Err(Error::NotFound {
            what: "config files",
            name: instance.name.clone(),
        });
    }

    let backup_dir = paths.config_backups_dir();
    let base_name = format!(
        "{}-{}",
        kiri_fs::to_file_name(&instance.name),
        utc_timestamp(unix_seconds())
    );
    let (backup_name, output) =
        resolve_backup_target(&backup_dir, name, &base_name, "config backup")?;
    write_archive(&game_dir, &entries, &output)?;
    let size = fs::metadata(&output)
        .map_err(|source| Error::io(&output, source))?
        .len();
    Ok(BackupResult {
        name: backup_name,
        path: output,
        files: entries.files.len(),
        size,
    })
}

pub fn list_config_backups(paths: &Paths) -> Result<Vec<BackupEntry>> {
    list_zip_entries(&paths.config_backups_dir())
}

pub fn config_restore_conflicts(
    paths: &Paths,
    backup: &str,
    instance: &Instance,
) -> Result<Vec<String>> {
    validate_backup_name(backup)?;
    let archive_path = paths.config_backups_dir().join(format!("{backup}.zip"));
    let mut archive = open_archive(&archive_path, "config backup", backup)?;
    let game_dir = paths.instance_game_dir(&instance.id);
    let mut conflicts = Vec::new();

    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: archive_path.clone(),
            source,
        })?;
        if entry.is_symlink() {
            continue;
        }

        let name = entry.name().map_err(|source| Error::Zip {
            path: archive_path.clone(),
            source,
        })?;
        if entry.is_dir() {
            let trimmed = name.trim_end_matches('/');
            if !trimmed.is_empty() {
                kiri_fs::safe_join(&game_dir, trimmed)?;
            }

            continue;
        }

        let target = kiri_fs::safe_join(&game_dir, &name)?;
        if target.exists() {
            conflicts.push(name.into_owned());
        }
    }

    conflicts.sort();
    Ok(conflicts)
}

pub fn restore_config(paths: &Paths, backup: &str, instance: &Instance) -> Result<RestoreResult> {
    let instance_dir = require_instance_dir(paths, instance)?;
    validate_backup_name(backup)?;
    let archive_path = paths.config_backups_dir().join(format!("{backup}.zip"));
    let mut archive = open_archive(&archive_path, "config backup", backup)?;

    let lock_path = instance_dir.join(".lock");
    let _stopped = require_stopped(paths, instance)?;
    let _lock = FileLock::exclusive(&lock_path).map_err(|source| Error::io(&lock_path, source))?;

    let game_dir = paths.instance_game_dir(&instance.id);
    validate_archive_entries(&mut archive, &archive_path, &game_dir)?;
    fs::create_dir_all(&game_dir).map_err(|source| Error::io(&game_dir, source))?;

    let mut files = 0;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: archive_path.clone(),
            source,
        })?;
        if entry.is_symlink() {
            continue;
        }

        let name = entry
            .name()
            .map_err(|source| Error::Zip {
                path: archive_path.clone(),
                source,
            })?
            .into_owned();
        if entry.is_dir() {
            let trimmed = name.trim_end_matches('/');
            if !trimmed.is_empty() {
                let target = kiri_fs::safe_join(&game_dir, trimmed)?;
                fs::create_dir_all(&target).map_err(|source| Error::io(target, source))?;
            }

            continue;
        }

        let target = kiri_fs::safe_join(&game_dir, &name)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        kiri_fs::write_reader(&target, &mut entry).map_err(|source| Error::io(target, source))?;
        files += 1;
    }

    Ok(RestoreResult { files })
}

pub fn remove_config_backup(paths: &Paths, backup: &str) -> Result<()> {
    validate_backup_name(backup)?;
    let archive_path = paths.config_backups_dir().join(format!("{backup}.zip"));
    match fs::remove_file(&archive_path) {
        Ok(()) => Ok(()),
        Err(source) if source.kind() == io::ErrorKind::NotFound => Err(Error::NotFound {
            what: "config backup",
            name: backup.to_owned(),
        }),
        Err(source) => Err(Error::io(archive_path, source)),
    }
}

pub(crate) fn require_instance_dir(paths: &Paths, instance: &Instance) -> Result<PathBuf> {
    let instance_dir = paths.instance_dir(&instance.id);
    if !instance_dir.is_dir() {
        return Err(Error::NotFound {
            what: "instance",
            name: instance.name.clone(),
        });
    }

    Ok(instance_dir)
}

fn resolve_backup_target(
    dir: &Path,
    explicit_name: Option<&str>,
    default_base: &str,
    what: &'static str,
) -> Result<(String, PathBuf)> {
    match explicit_name {
        Some(name) => {
            validate_backup_name(name)?;
            let output = dir.join(format!("{name}.zip"));
            if output.exists() {
                return Err(Error::AlreadyExists {
                    what,
                    name: name.to_owned(),
                });
            }

            Ok((name.to_owned(), output))
        }
        None => {
            let mut candidate = default_base.to_owned();
            let mut suffix = 1u32;
            loop {
                let output = dir.join(format!("{candidate}.zip"));
                if !output.exists() {
                    return Ok((candidate, output));
                }

                candidate = format!("{default_base}-{suffix}");
                suffix += 1;
            }
        }
    }
}

fn list_zip_entries(dir: &Path) -> Result<Vec<BackupEntry>> {
    let listing = match fs::read_dir(dir) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(dir, source)),
    };

    let mut entries = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|source| Error::io(dir, source))?;
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(&path, source))?;
        if !file_type.is_file() {
            continue;
        }

        let Ok(file_name) = entry.file_name().into_string() else {
            continue;
        };
        let Some(name) = file_name.strip_suffix(".zip") else {
            continue;
        };
        let size = entry
            .metadata()
            .map_err(|source| Error::io(&path, source))?
            .len();
        entries.push(BackupEntry {
            name: name.to_owned(),
            path,
            size,
        });
    }

    entries.sort_by(|left, right| left.name.cmp(&right.name));
    Ok(entries)
}
