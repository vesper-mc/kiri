use std::{fs, io, mem::DropGuard, path::Path};

use kiri_registry::{PersistedRegistry, Registry, nameable::compare_alphabetically};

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

fn validate_name(name: &str) -> Result<()> {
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
