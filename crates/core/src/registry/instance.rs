use std::{
    fs::{self, File},
    io::{self, Read},
    mem::DropGuard,
    path::{Path, PathBuf},
};

use kiri_fs::FileLock;
use kiri_registry::{PersistedRegistry, Registry};
use zip::{ZipArchive, result::ZipError};

use crate::{
    archive::{
        ArchiveEntries, collect_directory, extract_archive_entries, open_archive,
        validate_archive_entries, write_archive,
    },
    backup,
    dedicated_server::properties::Properties,
    error::{Error, Result},
    game_lock::require_stopped,
    instance::{Instance, InstanceId},
    other_launcher::is_launcher_file,
    paths::Paths,
};

const WHAT: &str = "instance";
const EULA_FILE: &str = ".minecraft/eula.txt";
pub(crate) const LOCAL_SERVER: [(&str, &str); 3] = [
    ("server-ip", "127.0.0.1"),
    ("online-mode", "false"),
    ("white-list", "false"),
];
const LINKED_DIRS: &[&str] = &["mods", "plugins", "resourcepacks", "shaderpacks"];
const LINKED_EXTENSIONS: &[&str] = &["jar", "zip", "disabled"];

#[derive(Debug)]
pub struct UnreadableInstance {
    pub id: InstanceId,
    pub error: Error,
}

pub struct InstanceRegistry {
    paths: Paths,
    entries: Registry<Instance>,
    unreadable: Vec<UnreadableInstance>,
}

impl InstanceRegistry {
    /// Skips directories without an `instance.json`; broken ones end up in `unreadable`.
    pub fn load(paths: &Paths) -> Result<Self> {
        let directory = paths.instances();
        let mut ids: Vec<InstanceId> = match fs::read_dir(&directory) {
            Ok(listing) => listing
                .filter_map(|entry| InstanceId::parse(entry.ok()?.file_name().to_str()?))
                .collect(),
            Err(source) if source.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(source) => return Err(Error::io(directory, source)),
        };
        ids.sort_unstable();

        let mut entries = Registry::default();
        let mut unreadable = Vec::new();
        for id in ids {
            let registered = read(paths, &id).and_then(|instance| {
                entries
                    .register(instance)
                    .map_err(|taken: Instance| already_exists(&taken.name))
            });
            match registered {
                Ok(()) | Err(Error::NotFound { .. }) => {}
                Err(error) => unreadable.push(UnreadableInstance { id, error }),
            }
        }

        Ok(Self {
            paths: paths.clone(),
            entries,
            unreadable,
        })
    }

    pub fn unreadable(&self) -> &[UnreadableInstance] {
        &self.unreadable
    }

    /// The id and name stay whatever `change` does to them; the file is written before the registry changes.
    pub fn update(&mut self, name: &str, change: impl FnOnce(&mut Instance)) -> Result<()> {
        self.rewrite(name, |instance| {
            let stored_name = instance.name.clone();
            change(instance);
            instance.name = stored_name;
        })
    }

    pub fn rename(&mut self, name: &str, new_name: &str) -> Result<()> {
        validate_name(new_name)?;
        let _lock = self.lock()?;
        let id = &self.stored(name)?.id;
        if self
            .entries
            .get(new_name)
            .is_some_and(|taken| taken.id != *id)
        {
            return Err(already_exists(new_name));
        }

        self.rewrite(name, |instance| instance.name = new_name.to_owned())
    }

    pub fn duplicate(&mut self, source: &str, name: &str) -> Result<Instance> {
        let source = self.stored(source)?.clone();
        let _stopped = require_stopped(&self.paths, &source)?;
        let source_dir = self.paths.instance_dir(&source.id);
        let _lock = lock_instance(&self.paths, &source, FileLock::shared)?;
        let duplicate = Instance {
            id: InstanceId::generate(),
            name: name.to_owned(),
            ..read(&self.paths, &source.id)?
        };
        self.create(duplicate, |staging| {
            let skip = |path: &Path| {
                path == ".lock" || path == "instance.json" || path == Path::new(EULA_FILE)
            };
            kiri_fs::copy_dir_with(&source_dir, staging, &skip, &link_or_copy_file)
                .map_err(|source| Error::io(&source_dir, source))
        })
    }

    pub fn export(&self, source: &str, output: &Path) -> Result<usize> {
        let source = self.stored(source)?;
        let _stopped = require_stopped(&self.paths, source)?;
        let source_dir = self.paths.instance_dir(&source.id);
        let _lock = lock_instance(&self.paths, source, FileLock::shared)?;
        let mut entries = ArchiveEntries::default();
        collect_directory(&source_dir, &source_dir, &mut entries)?;
        entries
            .files
            .retain(|file| file != ".lock" && file != EULA_FILE);
        write_archive(&source_dir, &entries, output)?;
        Ok(entries.files.len())
    }

    pub fn import(&mut self, archive_path: &Path, name: &str) -> Result<Instance> {
        self.require_free_name(name)?;
        let mut archive = open_archive(
            archive_path,
            "instance archive",
            &archive_path.to_string_lossy(),
        )?;
        let instance = read_archive_instance(&mut archive, archive_path, name)?;
        validate_archive_entries(
            &mut archive,
            archive_path,
            &self.paths.instance_dir(&instance.id),
        )?;
        self.create(instance, |staging| {
            extract_archive_entries(&mut archive, archive_path, "", staging)?;
            let _ = fs::remove_file(staging.join(".lock"));
            Ok(())
        })
    }

    /// Copies everything in `game_dir` except what another launcher keeps there for itself.
    pub fn add_with_game_dir(&mut self, instance: Instance, game_dir: &Path) -> Result<Instance> {
        self.create(instance, |staging| {
            if !game_dir.is_dir() {
                return Ok(());
            }

            let target = staging.join(".minecraft");
            let skip = |path: &Path| path.to_str().is_some_and(is_launcher_file);
            kiri_fs::copy_dir_with(game_dir, &target, &skip, &|from, to| {
                fs::copy(from, to).map(|_| ())
            })
            .map_err(|source| Error::io(game_dir, source))
        })
    }

    fn stored(&self, name: &str) -> Result<&Instance> {
        self.entries.get(name).ok_or_else(|| not_found(name))
    }

    fn require_free_name(&self, name: &str) -> Result<()> {
        validate_name(name)?;
        match self.entries.get(name) {
            Some(_) => Err(already_exists(name)),
            None => Ok(()),
        }
    }

    fn lock(&mut self) -> Result<FileLock> {
        let instances = self.paths.instances();
        fs::create_dir_all(&instances).map_err(|source| Error::io(&instances, source))?;
        let lock_path = instances.join(".lock");
        let lock =
            FileLock::exclusive(&lock_path).map_err(|source| Error::io(lock_path, source))?;
        *self = Self::load(&self.paths)?;
        Ok(lock)
    }

    fn create(
        &mut self,
        instance: Instance,
        fill: impl FnOnce(&Path) -> Result<()>,
    ) -> Result<Instance> {
        self.require_free_name(&instance.name)?;
        let instances = self.paths.instances();
        fs::create_dir_all(&instances).map_err(|source| Error::io(&instances, source))?;
        let staging = kiri_fs::temp_path(&instances.join(format!(".tmp.{}", instance.id)), "dir");
        fs::create_dir(&staging).map_err(|source| Error::io(&staging, source))?;
        let guard = DropGuard::new(staging, |dir| {
            let _ = fs::remove_dir_all(dir);
        });
        fill(&guard)?;
        let game_dir = guard.join(".minecraft");
        fs::create_dir_all(&game_dir).map_err(|source| Error::io(&game_dir, source))?;
        write_json(&guard.join("instance.json"), &instance)?;

        let _lock = self.lock()?;
        self.require_free_name(&instance.name)?;
        let directory = self.paths.instance_dir(&instance.id);
        fs::rename(&*guard, &directory).map_err(|source| Error::io(&directory, source))?;
        DropGuard::dismiss(guard);
        let _ = kiri_fs::sync_parent_dir(&directory);
        self.register(instance.clone())?;
        Ok(instance)
    }

    fn rewrite(&mut self, name: &str, change: impl FnOnce(&mut Instance)) -> Result<()> {
        let stored = self.stored(name)?;
        let id = stored.id.clone();
        let _lock = lock_instance(&self.paths, stored, FileLock::exclusive)?;
        let mut instance = read(&self.paths, &id)?;
        change(&mut instance);
        instance.id = id;
        write_json(&self.paths.instance_json(&instance.id), &instance)?;
        self.entries.unregister(name);
        self.register(instance)
    }

    fn register(&mut self, instance: Instance) -> Result<()> {
        self.entries
            .register(instance)
            .map_err(|taken| already_exists(&taken.name))
    }

    fn delete(&mut self, instance: &Instance) -> Result<()> {
        delete_directory(&self.paths, instance)?;
        let _ = fs::remove_file(self.paths.instance_running_lock(&instance.id));
        crate::running::cleanup_instance(&self.paths, &instance.id);
        self.entries.unregister(&instance.name);
        backup::mark_removed(&self.paths, instance)
    }
}

impl PersistedRegistry for InstanceRegistry {
    type Entry = Instance;
    type Error = Error;

    fn entries(&self) -> &Registry<Instance> {
        &self.entries
    }

    fn add(&mut self, instance: Instance) -> Result<()> {
        if instance.side.is_server() {
            return self.create(instance, write_server_properties).map(|_| ());
        }

        let default_options = self.paths.default_options();
        self.create(instance, |staging| {
            if !default_options.is_file() {
                return Ok(());
            }

            let game_dir = staging.join(".minecraft");
            fs::create_dir(&game_dir).map_err(|source| Error::io(&game_dir, source))?;
            fs::copy(&default_options, game_dir.join("options.txt"))
                .map(|_| ())
                .map_err(|source| Error::io(default_options, source))
        })
        .map(|_| ())
    }

    fn remove(&mut self, name: &str) -> Result<Instance> {
        let instance = self.stored(name)?.clone();
        let _stopped = require_stopped(&self.paths, &instance)?;
        self.delete(&instance)?;
        Ok(instance)
    }

    fn clear(&mut self) -> Result<usize> {
        let instances: Vec<Instance> = self.entries.iter().cloned().collect();
        let _stopped = instances
            .iter()
            .map(|instance| require_stopped(&self.paths, instance))
            .collect::<Result<Vec<_>>>()?;
        for instance in &instances {
            self.delete(instance)?;
        }

        Ok(instances.len())
    }
}

fn read(paths: &Paths, id: &InstanceId) -> Result<Instance> {
    let file = paths.instance_json(id);
    let contents = fs::read(&file).map_err(|source| io_error(id.as_str(), &file, source))?;
    let stored: Instance = serde_json::from_slice(&contents)?;
    let name = if stored.name.is_empty() {
        id.to_string()
    } else {
        stored.name
    };
    Ok(Instance {
        id: id.clone(),
        name,
        ..stored
    })
}

/// Only this computer can reach the server, and players need neither a Microsoft account nor an entry in the whitelist.
fn write_server_properties(staging: &Path) -> Result<()> {
    let game_dir = staging.join(".minecraft");
    fs::create_dir(&game_dir).map_err(|source| Error::io(&game_dir, source))?;
    let mut properties = Properties::default();
    for (key, value) in LOCAL_SERVER {
        properties.set(key, value)?;
    }

    properties.save(&game_dir.join("server.properties"))
}

fn lock_instance(
    paths: &Paths,
    instance: &Instance,
    lock: fn(PathBuf) -> io::Result<FileLock>,
) -> Result<FileLock> {
    let lock_path = paths.instance_dir(&instance.id).join(".lock");
    lock(lock_path.clone()).map_err(|source| io_error(&instance.name, &lock_path, source))
}

fn delete_directory(paths: &Paths, instance: &Instance) -> Result<()> {
    let directory = paths.instance_dir(&instance.id);
    let staged = kiri_fs::temp_path(
        &paths.instances().join(format!(".removing.{}", instance.id)),
        "dir",
    );
    fs::rename(&directory, &staged)
        .map_err(|source| io_error(&instance.name, &directory, source))?;
    let _ = kiri_fs::sync_parent_dir(&directory);
    fs::remove_dir_all(&staged).map_err(|source| Error::io(&staged, source))
}

fn write_json(file: &Path, instance: &Instance) -> Result<()> {
    kiri_fs::write(file, serde_json::to_vec_pretty(instance)?)
        .map_err(|source| Error::io(file, source))
}

pub(crate) fn link_or_copy_file(from: &Path, to: &Path) -> io::Result<()> {
    let is_linked = matches!(
        (from.parent().and_then(Path::file_name), from.extension()),
        (Some(directory), Some(extension))
            if LINKED_DIRS.iter().any(|linked| directory == *linked)
                && LINKED_EXTENSIONS.iter().any(|linked| extension == *linked)
    );
    if is_linked && fs::hard_link(from, to).is_ok() {
        return Ok(());
    }

    fs::copy(from, to).map(|_| ())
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
        id: InstanceId::generate(),
        name: name.to_owned(),
        ..stored
    })
}

pub fn validate_name(name: &str) -> Result<()> {
    let valid = !name.is_empty() && name.trim() == name && !name.contains(char::is_control);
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
