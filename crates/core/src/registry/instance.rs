use std::{fs, io, path::Path};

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
        let mut instance = self
            .entries
            .get(name)
            .ok_or_else(|| not_found(name))?
            .clone();
        let stored_name = instance.name.clone();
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
        let instances = self.paths.instances();
        fs::create_dir_all(&instances).map_err(|source| Error::io(&instances, source))?;
        let directory = self.paths.instance_dir(&instance.name);
        fs::create_dir(&directory).map_err(|source| match source.kind() {
            io::ErrorKind::AlreadyExists => already_exists(&instance.name),
            _ => Error::io(&directory, source),
        })?;

        populate(&self.paths, &instance).inspect_err(|_| {
            let _ = fs::remove_dir_all(&directory);
        })?;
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
    fs::remove_dir_all(&directory).map_err(|source| io_error(name, &directory, source))
}

fn populate(paths: &Paths, instance: &Instance) -> Result<()> {
    let game_dir = paths.instance_game_dir(&instance.name);
    fs::create_dir(&game_dir).map_err(|source| Error::io(&game_dir, source))?;
    write_json(paths, instance)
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
