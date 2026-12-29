use std::{
    fs, io,
    path::{Path, PathBuf},
};

use crate::{
    error::{Error, Result},
    instance::Instance,
    paths::Paths,
    registry::instance::link_or_copy_file,
};

const SHARED: [&str; 3] = ["mods", "resourcepacks", "shaderpacks"];
const LEFT_OUT: [&str; 5] = ["saves", "logs", "crash-reports", "screenshots", "resources"];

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
    let staging = kiri_fs::with_suffix(directory, ".new");
    remove(&staging)?;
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
    remove(target)?;
    if !source.is_dir() {
        return Ok(());
    }

    kiri_fs::copy_dir_with(source, target, &|_| false, &link_or_copy_file)
        .map_err(|error| Error::io(source, error))
}

fn remove(directory: &Path) -> Result<()> {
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
