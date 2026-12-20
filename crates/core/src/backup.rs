use std::{
    fs::{self, File},
    io,
    mem::DropGuard,
    path::{Path, PathBuf},
};

use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{
    error::{Error, Result},
    paths::Paths,
    time::{unix_seconds, utc_timestamp},
};

pub const CONFIG_FILES: &[&str] = &[
    "options.txt",
    "optionsof.txt",
    "optionsshaders.txt",
    "servers.dat",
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
    let valid = !name.starts_with('.')
        && !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidBackupName {
            name: name.to_owned(),
        })
    }
}

pub fn list_worlds(paths: &Paths, instance: &str) -> Result<Vec<String>> {
    let saves_dir = paths.instance_saves_dir(instance);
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

    worlds.sort();
    Ok(worlds)
}

pub fn world_exists(paths: &Paths, instance: &str, world: &str) -> Result<bool> {
    let world = kiri_fs::safe_segment(world)?;
    Ok(paths.instance_saves_dir(instance).join(world).exists())
}

pub fn backup_world(
    paths: &Paths,
    instance: &str,
    world: &str,
    name: Option<&str>,
) -> Result<BackupResult> {
    let instance_dir = require_instance_dir(paths, instance)?;
    let world = kiri_fs::safe_segment(world)?;
    let world_dir = paths.instance_saves_dir(instance).join(world);
    if !world_dir.is_dir() {
        return Err(Error::NotFound {
            what: "world",
            name: world.to_owned(),
        });
    }

    let lock_path = instance_dir.join(".lock");
    let _lock =
        kiri_fs::FileLock::shared(&lock_path).map_err(|source| Error::io(&lock_path, source))?;

    let backup_dir = paths.world_backups_dir(instance, world)?;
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
    instance: &str,
    world: Option<&str>,
) -> Result<Vec<WorldBackupEntry>> {
    let mut backups = Vec::new();
    match world {
        Some(world) => {
            let world = kiri_fs::safe_segment(world)?;
            let dir = paths.world_backups_dir(instance, world)?;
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
            let root = paths.instance_world_backups_dir(instance);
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
    instance: &str,
    world: &str,
    backup: &str,
) -> Result<RestoreResult> {
    let instance_dir = require_instance_dir(paths, instance)?;
    let world = kiri_fs::safe_segment(world)?;
    validate_backup_name(backup)?;

    let archive_path = paths
        .world_backups_dir(instance, world)?
        .join(format!("{backup}.zip"));
    let mut archive = open_archive(&archive_path, "world backup", backup)?;

    let lock_path = instance_dir.join(".lock");
    let _lock =
        kiri_fs::FileLock::exclusive(&lock_path).map_err(|source| Error::io(&lock_path, source))?;

    let saves_dir = paths.instance_saves_dir(instance);
    let target_dir = saves_dir.join(world);
    validate_archive_entries(&mut archive, &archive_path, &target_dir)?;

    fs::create_dir_all(&saves_dir).map_err(|source| Error::io(&saves_dir, source))?;
    let staging = kiri_fs::temp_path(&saves_dir.join(format!(".tmp.{world}")), "dir");
    fs::create_dir(&staging).map_err(|source| Error::io(&staging, source))?;
    let guard = DropGuard::new(staging, |dir| {
        let _ = fs::remove_dir_all(dir);
    });
    let files = extract_archive_entries(&mut archive, &archive_path, &guard)?;

    let replaced = if target_dir.exists() {
        let displaced = kiri_fs::temp_path(&saves_dir.join(format!(".replacing.{world}")), "dir");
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

pub fn remove_world_backup(paths: &Paths, instance: &str, world: &str, backup: &str) -> Result<()> {
    let world = kiri_fs::safe_segment(world)?;
    validate_backup_name(backup)?;
    let backup_dir = paths.world_backups_dir(instance, world)?;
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

pub fn backup_config(paths: &Paths, instance: &str, name: Option<&str>) -> Result<BackupResult> {
    let instance_dir = require_instance_dir(paths, instance)?;
    let lock_path = instance_dir.join(".lock");
    let _lock =
        kiri_fs::FileLock::shared(&lock_path).map_err(|source| Error::io(&lock_path, source))?;

    let game_dir = paths.instance_game_dir(instance);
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
            name: instance.to_owned(),
        });
    }

    let backup_dir = paths.config_backups_dir();
    let base_name = format!("{instance}-{}", utc_timestamp(unix_seconds()));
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
    instance: &str,
) -> Result<Vec<String>> {
    validate_backup_name(backup)?;
    let archive_path = paths.config_backups_dir().join(format!("{backup}.zip"));
    let mut archive = open_archive(&archive_path, "config backup", backup)?;
    let game_dir = paths.instance_game_dir(instance);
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

pub fn restore_config(paths: &Paths, backup: &str, instance: &str) -> Result<RestoreResult> {
    let instance_dir = require_instance_dir(paths, instance)?;
    validate_backup_name(backup)?;
    let archive_path = paths.config_backups_dir().join(format!("{backup}.zip"));
    let mut archive = open_archive(&archive_path, "config backup", backup)?;

    let lock_path = instance_dir.join(".lock");
    let _lock =
        kiri_fs::FileLock::exclusive(&lock_path).map_err(|source| Error::io(&lock_path, source))?;

    let game_dir = paths.instance_game_dir(instance);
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

fn require_instance_dir(paths: &Paths, instance: &str) -> Result<PathBuf> {
    let instance_dir = paths.instance_dir(instance);
    if !instance_dir.is_dir() {
        return Err(Error::NotFound {
            what: "instance",
            name: instance.to_owned(),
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

#[derive(Default)]
struct ArchiveEntries {
    files: Vec<String>,
    empty_dirs: Vec<String>,
}

fn collect_directory(root: &Path, dir: &Path, out: &mut ArchiveEntries) -> Result<()> {
    let mut entries = fs::read_dir(dir)
        .map_err(|source| Error::io(dir, source))?
        .collect::<io::Result<Vec<_>>>()
        .map_err(|source| Error::io(dir, source))?;
    entries.sort_by_key(fs::DirEntry::file_name);

    let at_root = dir == root;
    let mut has_children = false;
    for entry in entries {
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        if file_type.is_symlink() {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            has_children = true;
            collect_directory(root, &path, out)?;
        } else if file_type.is_file() {
            has_children = true;
            out.files.push(normalized_relative(root, &path));
        }
    }

    if !at_root && !has_children {
        out.empty_dirs.push(normalized_relative(root, dir));
    }

    Ok(())
}

fn normalized_relative(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .components()
        .map(|component| component.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

fn write_archive(root: &Path, entries: &ArchiveEntries, output: &Path) -> Result<()> {
    if let Some(parent) = output.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
    }

    let tmp_path = kiri_fs::temp_path(output, "tmp");
    let tmp = DropGuard::new(tmp_path, |path| {
        let _ = fs::remove_file(path);
    });
    let file = File::create(&*tmp).map_err(|source| Error::io(&*tmp, source))?;
    let mut writer = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let zip_error = |source| Error::Zip {
        path: output.to_path_buf(),
        source,
    };

    for directory in &entries.empty_dirs {
        writer
            .add_directory(format!("{directory}/"), options)
            .map_err(zip_error)?;
    }

    for relative in &entries.files {
        let source_path = root.join(relative);
        writer.start_file(relative, options).map_err(zip_error)?;
        let mut input =
            File::open(&source_path).map_err(|source| Error::io(&source_path, source))?;
        io::copy(&mut input, &mut writer).map_err(|source| Error::io(&*tmp, source))?;
    }

    let file = writer.finish().map_err(zip_error)?;
    file.sync_all().map_err(|source| Error::io(&*tmp, source))?;
    drop(file);
    fs::rename(&*tmp, output).map_err(|source| Error::io(output, source))?;
    DropGuard::dismiss(tmp);
    let _ = kiri_fs::sync_parent_dir(output);
    Ok(())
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

fn open_archive(path: &Path, what: &'static str, name: &str) -> Result<ZipArchive<File>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(Error::NotFound {
                what,
                name: name.to_owned(),
            });
        }
        Err(source) => return Err(Error::io(path, source)),
    };
    ZipArchive::new(file).map_err(|source| Error::Zip {
        path: path.to_path_buf(),
        source,
    })
}

fn validate_archive_entries(
    archive: &mut ZipArchive<File>,
    archive_path: &Path,
    target_dir: &Path,
) -> Result<()> {
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        if entry.is_symlink() {
            continue;
        }

        let name = entry.name().map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        let relative = if entry.is_dir() {
            name.trim_end_matches('/')
        } else {
            &*name
        };
        if relative.is_empty() {
            continue;
        }

        kiri_fs::safe_join(target_dir, relative)?;
    }

    Ok(())
}

fn extract_archive_entries(
    archive: &mut ZipArchive<File>,
    archive_path: &Path,
    staging_dir: &Path,
) -> Result<usize> {
    let mut files = 0;
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        if entry.is_symlink() {
            continue;
        }

        let name = entry
            .name()
            .map_err(|source| Error::Zip {
                path: archive_path.to_path_buf(),
                source,
            })?
            .into_owned();
        if entry.is_dir() {
            let trimmed = name.trim_end_matches('/');
            if !trimmed.is_empty() {
                let target = kiri_fs::safe_join(staging_dir, trimmed)?;
                fs::create_dir_all(&target).map_err(|source| Error::io(target, source))?;
            }

            continue;
        }

        let target = kiri_fs::safe_join(staging_dir, &name)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        let mut out = File::create(&target).map_err(|source| Error::io(&target, source))?;
        io::copy(&mut entry, &mut out).map_err(|source| Error::io(&target, source))?;
        files += 1;
    }

    Ok(files)
}
