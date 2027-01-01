use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{
    error::{Error, Result},
    game_lock::hold_client,
    instance::{Instance, InstanceId},
    paths::Paths,
    registry::instance::link_or_copy_file,
};

const SHARED: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];
const LEFT_OUT: [&str; 5] = ["saves", "logs", "crash-reports", "screenshots", "resources"];
const STAGING_SUFFIX: &str = ".new";

pub fn list(paths: &Paths, id: &InstanceId) -> Result<Vec<String>> {
    let clients_dir = paths.instance_clients_dir(id);
    let listing = match fs::read_dir(&clients_dir) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(clients_dir, source)),
    };

    let mut clients = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|source| Error::io(&clients_dir, source))?;
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        if !file_type.is_dir() {
            continue;
        }

        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !name.starts_with('.') && !name.ends_with(STAGING_SUFFIX) {
            clients.push(name);
        }
    }

    clients.sort_unstable();
    Ok(clients)
}

pub fn directory(paths: &Paths, id: &InstanceId, client: &str) -> Result<PathBuf> {
    let path = paths.instance_client_dir(id, client)?;
    if !client.ends_with(STAGING_SUFFIX) && path.is_dir() {
        Ok(path)
    } else {
        Err(Error::NotFound {
            what: "client",
            name: client.to_owned(),
        })
    }
}

pub fn remove(paths: &Paths, instance: &Instance, client: &str) -> Result<()> {
    let path = directory(paths, &instance.id, client)?;
    let lock = hold_client(paths, instance, client)?;
    if !path.is_dir() {
        return Err(Error::NotFound {
            what: "client",
            name: client.to_owned(),
        });
    }

    let clients_dir = paths.instance_clients_dir(&instance.id);
    let displaced = kiri_fs::temp_path(&clients_dir.join(format!(".removing.{client}")), "dir");
    fs::rename(&path, &displaced).map_err(|source| Error::io(&path, source))?;
    let _ = kiri_fs::sync_parent_dir(&path);
    fs::remove_dir_all(&displaced).map_err(|source| Error::io(&displaced, source))?;
    drop(lock);
    let _ = fs::remove_file(paths.instance_client_lock(&instance.id, client)?);
    crate::running::cleanup_client(paths, &instance.id, client);
    let _ = fs::remove_dir(&clients_dir);
    Ok(())
}

/// Mods and packs are taken from the instance every time, everything else only the first time.
pub fn prepare_directory(paths: &Paths, instance: &Instance, client: &str) -> Result<PathBuf> {
    let source = paths.instance_game_dir(&instance.id);
    let directory = paths.instance_client_dir(&instance.id, client)?;
    if !directory.is_dir() {
        create(&source, &directory)?;
    }

    for shared in SHARED {
        replace(&source.join(shared), &directory.join(shared))?;
    }

    Ok(directory)
}

fn create(source: &Path, directory: &Path) -> Result<()> {
    let staging = kiri_fs::with_suffix(directory, STAGING_SUFFIX);
    remove_dir(&staging)?;
    let skip = |path: &Path| {
        SHARED
            .iter()
            .chain(&LEFT_OUT)
            .any(|name| path == Path::new(name))
    };
    kiri_fs::copy_dir_with(source, &staging, &skip, &copy_regular_file)
        .map_err(|error| Error::io(source, error))?;
    fs::rename(&staging, directory).map_err(|source| Error::io(directory, source))
}

fn replace(source: &Path, target: &Path) -> Result<()> {
    remove_dir(target)?;
    if !source.is_dir() {
        return Ok(());
    }

    kiri_fs::copy_dir_with(source, target, &|_| false, &link_or_copy_file)
        .map_err(|error| Error::io(source, error))
}

fn remove_dir(directory: &Path) -> Result<()> {
    match fs::remove_dir_all(directory) {
        Err(source) if source.kind() != io::ErrorKind::NotFound => {
            Err(Error::io(directory, source))
        }
        _ => Ok(()),
    }
}

fn copy_regular_file(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_file() {
        fs::copy(from, to)?;
    }

    Ok(())
}
