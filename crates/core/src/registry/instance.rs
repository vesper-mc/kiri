use std::{
    fs::{self, File},
    io::{self, Read, Write},
    mem::DropGuard,
    path::Path,
};

use kiri_registry::{PersistedRegistry, Registry, nameable::compare_alphabetically};
use zip::{CompressionMethod, ZipArchive, ZipWriter, result::ZipError, write::SimpleFileOptions};

use crate::{
    error::{Error, Result},
    instance::Instance,
    paths::Paths,
};

const WHAT: &str = "instance";

pub struct InstanceRegistry {
    paths: Paths,
    entries: Registry<Instance>,
}

impl InstanceRegistry {
    /// Skips directories without a readable `instance.json`, but fails on a corrupt one.
    pub fn load(paths: &Paths) -> Result<Self> {
        let directory = paths.instances();
        let names = match fs::read_dir(&directory) {
            Ok(listing) => listing
                .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
                .collect(),
            Err(source) if source.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(source) => return Err(Error::io(directory, source)),
        };

        let mut instances = names
            .iter()
            .filter_map(|name| match read(paths, name) {
                Err(Error::NotFound { .. } | Error::InvalidInstanceName { .. }) => None,
                read => Some(read),
            })
            .collect::<Result<Vec<_>>>()?;
        instances.sort_by(compare_alphabetically);
        let mut entries = Registry::default();
        for instance in instances {
            entries
                .register(instance)
                .map_err(|taken| already_exists(&taken.name))?;
        }

        Ok(Self {
            paths: paths.clone(),
            entries,
        })
    }

    /// The name stays whatever `change` does to it; the file is written before the registry changes.
    pub fn update(&mut self, name: &str, change: impl FnOnce(&mut Instance)) -> Result<()> {
        let stored_name = self
            .entries
            .get(name)
            .ok_or_else(|| not_found(name))?
            .name
            .clone();
        let instance_dir = self.paths.instance_dir(&stored_name);
        if !instance_dir.is_dir() {
            return Err(not_found(&stored_name));
        }

        let lock_path = instance_dir.join(".lock");
        let _lock = kiri_fs::FileLock::exclusive(&lock_path)
            .map_err(|source| io_error(&stored_name, &lock_path, source))?;
        let mut instance = read(&self.paths, &stored_name)?;
        change(&mut instance);
        instance.name = stored_name;
        write_json(&self.paths, &instance)?;
        self.entries.unregister(name);
        self.entries
            .register(instance)
            .map_err(|taken| already_exists(&taken.name))
    }

    pub fn duplicate(&mut self, source: &str, name: &str) -> Result<Instance> {
        validate_name(name)?;
        if self.entries.get(name).is_some() {
            return Err(already_exists(name));
        }

        let stored_source = self
            .entries
            .get(source)
            .ok_or_else(|| not_found(source))?
            .name
            .clone();
        let source_dir = self.paths.instance_dir(&stored_source);
        if !source_dir.is_dir() {
            return Err(not_found(&stored_source));
        }

        let instances = self.paths.instances();
        let target_dir = self.paths.instance_dir(name);
        if target_dir.exists() {
            return Err(already_exists(name));
        }

        let lock_path = source_dir.join(".lock");
        let _lock = kiri_fs::FileLock::shared(&lock_path)
            .map_err(|source| io_error(&stored_source, &lock_path, source))?;
        let stored = read(&self.paths, &stored_source)?;
        let duplicate = Instance {
            name: name.to_owned(),
            ..stored
        };

        let staging = kiri_fs::temp_path(&instances.join(format!(".tmp.{name}")), "dir");
        fs::create_dir(&staging).map_err(|source| Error::io(&staging, source))?;
        let guard = DropGuard::new(staging, |dir| {
            let _ = fs::remove_dir_all(dir);
        });
        copy_instance_contents(&source_dir, &guard)?;
        let game_dir = guard.join(".minecraft");
        fs::create_dir_all(&game_dir).map_err(|source| Error::io(&game_dir, source))?;
        let json_file = guard.join("instance.json");
        kiri_fs::write(&json_file, serde_json::to_vec_pretty(&duplicate)?)
            .map_err(|source| Error::io(json_file, source))?;
        if target_dir.exists() {
            return Err(already_exists(name));
        }

        fs::rename(&*guard, &target_dir).map_err(|source| match source.kind() {
            io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => already_exists(name),
            _ => Error::io(&target_dir, source),
        })?;
        DropGuard::dismiss(guard);
        let _ = kiri_fs::sync_parent_dir(&target_dir);
        self.entries
            .register(duplicate.clone())
            .map_err(|taken| already_exists(&taken.name))?;
        Ok(duplicate)
    }

    pub fn export(&self, source: &str, output: &Path) -> Result<usize> {
        let stored_name = self
            .entries
            .get(source)
            .ok_or_else(|| not_found(source))?
            .name
            .clone();
        let source_dir = self.paths.instance_dir(&stored_name);
        if !source_dir.is_dir() {
            return Err(not_found(&stored_name));
        }

        let lock_path = source_dir.join(".lock");
        let _lock = kiri_fs::FileLock::shared(&lock_path)
            .map_err(|source| io_error(&stored_name, &lock_path, source))?;
        let stored = read(&self.paths, &stored_name)?;
        let mut entries = ArchiveEntries::default();
        collect_archive_entries(&source_dir, &source_dir, &mut entries)?;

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

        let json_bytes = serde_json::to_vec_pretty(&stored)?;
        writer
            .start_file("instance.json", options)
            .map_err(zip_error)?;
        writer
            .write_all(&json_bytes)
            .map_err(|source| Error::io(&*tmp, source))?;

        for directory in &entries.empty_dirs {
            writer
                .add_directory(format!("{directory}/"), options)
                .map_err(zip_error)?;
        }

        for relative in &entries.files {
            let source_path = source_dir.join(relative);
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
        Ok(1 + entries.files.len())
    }

    pub fn import(&mut self, archive_path: &Path, name: &str) -> Result<Instance> {
        validate_name(name)?;
        if self.entries.get(name).is_some() {
            return Err(already_exists(name));
        }

        let target_dir = self.paths.instance_dir(name);
        if target_dir.exists() {
            return Err(already_exists(name));
        }

        let archive_file =
            File::open(archive_path).map_err(|source| Error::io(archive_path, source))?;
        let mut archive = ZipArchive::new(archive_file).map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        let instance = read_archive_instance(&mut archive, archive_path, name)?;
        validate_archive_entries(&mut archive, archive_path, &target_dir)?;

        let instances = self.paths.instances();
        fs::create_dir_all(&instances).map_err(|source| Error::io(&instances, source))?;
        let staging = kiri_fs::temp_path(&instances.join(format!(".tmp.{name}")), "dir");
        fs::create_dir(&staging).map_err(|source| Error::io(&staging, source))?;
        let guard = DropGuard::new(staging, |dir| {
            let _ = fs::remove_dir_all(dir);
        });
        extract_archive_entries(&mut archive, archive_path, &guard)?;
        let game_dir = guard.join(".minecraft");
        fs::create_dir_all(&game_dir).map_err(|source| Error::io(&game_dir, source))?;
        let json_file = guard.join("instance.json");
        kiri_fs::write(&json_file, serde_json::to_vec_pretty(&instance)?)
            .map_err(|source| Error::io(json_file, source))?;
        if target_dir.exists() {
            return Err(already_exists(name));
        }

        fs::rename(&*guard, &target_dir).map_err(|source| match source.kind() {
            io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => already_exists(name),
            _ => Error::io(&target_dir, source),
        })?;
        DropGuard::dismiss(guard);
        let _ = kiri_fs::sync_parent_dir(&target_dir);
        self.entries
            .register(instance.clone())
            .map_err(|taken| already_exists(&taken.name))?;
        Ok(instance)
    }
}

impl PersistedRegistry for InstanceRegistry {
    type Entry = Instance;
    type Error = Error;

    fn entries(&self) -> &Registry<Instance> {
        &self.entries
    }

    fn add(&mut self, instance: Instance) -> Result<()> {
        validate_name(&instance.name)?;
        if self.entries.get(&instance.name).is_some() {
            return Err(already_exists(&instance.name));
        }

        let instances = self.paths.instances();
        fs::create_dir_all(&instances).map_err(|source| Error::io(&instances, source))?;
        let directory = self.paths.instance_dir(&instance.name);
        if directory.exists() {
            return Err(already_exists(&instance.name));
        }

        let staging = kiri_fs::temp_path(&instances.join(format!(".tmp.{}", instance.name)), "dir");
        fs::create_dir(&staging).map_err(|source| Error::io(&staging, source))?;
        let guard = DropGuard::new(staging, |dir| {
            let _ = fs::remove_dir_all(dir);
        });
        populate(&guard, &instance)?;
        if directory.exists() {
            return Err(already_exists(&instance.name));
        }

        fs::rename(&*guard, &directory).map_err(|source| match source.kind() {
            io::ErrorKind::AlreadyExists | io::ErrorKind::DirectoryNotEmpty => {
                already_exists(&instance.name)
            }
            _ => Error::io(&directory, source),
        })?;
        DropGuard::dismiss(guard);
        let _ = kiri_fs::sync_parent_dir(&directory);
        self.entries
            .register(instance)
            .map_err(|taken| already_exists(&taken.name))
    }

    fn remove(&mut self, name: &str) -> Result<Instance> {
        let existing = self.entries.get(name).ok_or_else(|| not_found(name))?;
        delete_directory(&self.paths, &existing.name)?;
        self.entries.unregister(name).ok_or_else(|| not_found(name))
    }

    fn clear(&mut self) -> Result<usize> {
        let names: Vec<String> = self
            .entries
            .iter()
            .map(|instance| instance.name.clone())
            .collect();
        for name in &names {
            delete_directory(&self.paths, name)?;
            self.entries.unregister(name);
        }

        Ok(names.len())
    }
}

fn read(paths: &Paths, name: &str) -> Result<Instance> {
    validate_name(name)?;
    let file = paths.instance_json(name);
    let contents = fs::read(&file).map_err(|source| io_error(name, &file, source))?;
    let stored: Instance = serde_json::from_slice(&contents)?;
    Ok(Instance {
        name: name.to_owned(),
        ..stored
    })
}

fn delete_directory(paths: &Paths, name: &str) -> Result<()> {
    let directory = paths.instance_dir(name);
    let staged = kiri_fs::temp_path(&paths.instances().join(format!(".removing.{name}")), "dir");
    fs::rename(&directory, &staged).map_err(|source| io_error(name, &directory, source))?;
    let _ = kiri_fs::sync_parent_dir(&directory);
    fs::remove_dir_all(&staged).map_err(|source| Error::io(&staged, source))
}

fn populate(directory: &Path, instance: &Instance) -> Result<()> {
    let game_dir = directory.join(".minecraft");
    fs::create_dir(&game_dir).map_err(|source| Error::io(&game_dir, source))?;
    let file = directory.join("instance.json");
    kiri_fs::write(&file, serde_json::to_vec_pretty(instance)?)
        .map_err(|source| Error::io(file, source))
}

fn write_json(paths: &Paths, instance: &Instance) -> Result<()> {
    let file = paths.instance_json(&instance.name);
    kiri_fs::write(&file, serde_json::to_vec_pretty(instance)?)
        .map_err(|source| Error::io(file, source))
}

fn copy_instance_contents(source_dir: &Path, target_dir: &Path) -> Result<()> {
    for entry in fs::read_dir(source_dir).map_err(|source| Error::io(source_dir, source))? {
        let entry = entry.map_err(|source| Error::io(source_dir, source))?;
        let file_name = entry.file_name();
        if file_name == ".lock" || file_name == "instance.json" {
            continue;
        }

        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        let from = entry.path();
        let to = target_dir.join(file_name);
        if file_type.is_dir() {
            kiri_fs::copy_dir(&from, &to).map_err(|source| Error::io(&to, source))?;
        } else if file_type.is_symlink() {
            copy_symlink(&from, &to).map_err(|source| Error::io(&to, source))?;
        } else {
            fs::copy(&from, &to).map_err(|source| Error::io(&to, source))?;
        }
    }

    Ok(())
}

fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    }

    #[cfg(not(unix))]
    {
        if from.is_file() {
            fs::copy(from, to).map(|_| ())
        } else {
            Ok(())
        }
    }
}

#[derive(Default)]
struct ArchiveEntries {
    files: Vec<String>,
    empty_dirs: Vec<String>,
}

fn collect_archive_entries(root: &Path, dir: &Path, out: &mut ArchiveEntries) -> Result<()> {
    let mut entries = fs::read_dir(dir)
        .map_err(|source| Error::io(dir, source))?
        .collect::<io::Result<Vec<_>>>()
        .map_err(|source| Error::io(dir, source))?;
    entries.sort_by_key(fs::DirEntry::file_name);

    let at_root = dir == root;
    let mut has_children = false;
    for entry in entries {
        let file_name = entry.file_name();
        if at_root && (file_name == ".lock" || file_name == "instance.json") {
            continue;
        }

        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        if file_type.is_symlink() {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            has_children = true;
            collect_archive_entries(root, &path, out)?;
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

fn read_archive_instance(
    archive: &mut ZipArchive<File>,
    archive_path: &Path,
    name: &str,
) -> Result<Instance> {
    let mut entry = match archive.by_name("instance.json") {
        Ok(entry) => entry,
        Err(ZipError::FileNotFound) => {
            return Err(Error::InvalidArchive {
                path: archive_path.to_path_buf(),
                reason: "missing instance.json".to_owned(),
            });
        }
        Err(source) => {
            return Err(Error::Zip {
                path: archive_path.to_path_buf(),
                source,
            });
        }
    };
    let mut contents = String::new();
    entry
        .read_to_string(&mut contents)
        .map_err(|source| Error::io(archive_path, source))?;
    drop(entry);

    let stored: Instance = serde_json::from_str(&contents)?;
    if stored.version.trim().is_empty() {
        return Err(Error::InvalidArchive {
            path: archive_path.to_path_buf(),
            reason: "missing Minecraft version in instance.json".to_owned(),
        });
    }

    Ok(Instance {
        name: name.to_owned(),
        ..stored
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
) -> Result<()> {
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

        if name == ".lock" || name == "instance.json" {
            continue;
        }

        let target = kiri_fs::safe_join(staging_dir, &name)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        let mut out = File::create(&target).map_err(|source| Error::io(&target, source))?;
        io::copy(&mut entry, &mut out).map_err(|source| Error::io(&target, source))?;
    }

    Ok(())
}

pub fn validate_name(name: &str) -> Result<()> {
    let valid = !name.starts_with('.')
        && !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'));
    if valid {
        Ok(())
    } else {
        Err(Error::InvalidInstanceName {
            name: name.to_owned(),
        })
    }
}

fn already_exists(name: &str) -> Error {
    Error::AlreadyExists {
        what: WHAT,
        name: name.to_owned(),
    }
}

fn not_found(name: &str) -> Error {
    Error::NotFound {
        what: WHAT,
        name: name.to_owned(),
    }
}

fn io_error(name: &str, path: &Path, source: io::Error) -> Error {
    match source.kind() {
        io::ErrorKind::NotFound | io::ErrorKind::NotADirectory => not_found(name),
        _ => Error::io(path, source),
    }
}
