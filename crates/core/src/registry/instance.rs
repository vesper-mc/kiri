use std::{
    fs::{self, File},
    io::{self, Read, Write},
    mem::DropGuard,
    path::{Path, PathBuf},
};

use kiri_fs::FileLock;
use kiri_registry::{PersistedRegistry, Registry};
use zip::{CompressionMethod, ZipArchive, ZipWriter, result::ZipError, write::SimpleFileOptions};

use crate::{
    backup,
    error::{Error, Result},
    instance::{Instance, InstanceId},
    other_launcher::is_launcher_file,
    paths::Paths,
};

const WHAT: &str = "instance";
const LINKED_DIRS: &[&str] = &["mods", "resourcepacks", "shaderpacks"];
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
        let source_dir = self.paths.instance_dir(&source.id);
        let _lock = lock_instance(&self.paths, &source, FileLock::shared)?;
        let duplicate = Instance {
            id: InstanceId::generate(),
            name: name.to_owned(),
            ..read(&self.paths, &source.id)?
        };
        self.create(duplicate, |staging| {
            let skip = |name: &str| matches!(name, ".lock" | "instance.json");
            copy_contents(&source_dir, staging, skip, link_or_copy_file)
        })
    }

    pub fn export(&self, source: &str, output: &Path) -> Result<usize> {
        let source = self.stored(source)?;
        let source_dir = self.paths.instance_dir(&source.id);
        let _lock = lock_instance(&self.paths, source, FileLock::shared)?;
        let stored = read(&self.paths, &source.id)?;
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
        self.require_free_name(name)?;
        let archive_file =
            File::open(archive_path).map_err(|source| Error::io(archive_path, source))?;
        let mut archive = ZipArchive::new(archive_file).map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        let instance = read_archive_instance(&mut archive, archive_path, name)?;
        validate_archive_entries(
            &mut archive,
            archive_path,
            &self.paths.instance_dir(&instance.id),
        )?;
        self.create(instance, |staging| {
            extract_archive_entries(&mut archive, archive_path, staging)
        })
    }

    /// Copies everything in `game_dir` except what another launcher keeps there for itself.
    pub fn add_with_game_dir(&mut self, instance: Instance, game_dir: &Path) -> Result<Instance> {
        self.create(instance, |staging| {
            if !game_dir.is_dir() {
                return Ok(());
            }

            let target = staging.join(".minecraft");
            fs::create_dir(&target).map_err(|source| Error::io(&target, source))?;
            copy_contents(game_dir, &target, is_launcher_file, |from, to| {
                fs::copy(from, to).map(|_| ())
            })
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
        self.delete(&instance)?;
        Ok(instance)
    }

    fn clear(&mut self) -> Result<usize> {
        let instances: Vec<Instance> = self.entries.iter().cloned().collect();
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

fn copy_contents(
    source_dir: &Path,
    target_dir: &Path,
    skip: fn(&str) -> bool,
    copy_file: fn(&Path, &Path) -> io::Result<()>,
) -> Result<()> {
    for entry in fs::read_dir(source_dir).map_err(|source| Error::io(source_dir, source))? {
        let entry = entry.map_err(|source| Error::io(source_dir, source))?;
        let file_name = entry.file_name();
        if file_name.to_str().is_some_and(skip) {
            continue;
        }

        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        let from = entry.path();
        let to = target_dir.join(file_name);
        if file_type.is_dir() {
            kiri_fs::copy_dir_with(&from, &to, &copy_file)
                .map_err(|source| Error::io(&to, source))?;
        } else if file_type.is_symlink() {
            copy_symlink(&from, &to).map_err(|source| Error::io(&to, source))?;
        } else {
            fs::copy(&from, &to).map_err(|source| Error::io(&to, source))?;
        }
    }

    Ok(())
}

fn link_or_copy_file(from: &Path, to: &Path) -> io::Result<()> {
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
        id: InstanceId::generate(),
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
