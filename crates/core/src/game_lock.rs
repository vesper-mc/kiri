use std::fs;

use kiri_fs::FileLock;

use crate::{
    error::{Error, Result},
    instance::Instance,
    paths::Paths,
};

/// An instance can run more than once at a time.
pub fn hold_while_running(paths: &Paths, instance: &Instance) -> Result<FileLock> {
    let path = paths.instance_running_lock(&instance.id);
    FileLock::try_shared(&path)
        .map_err(|source| Error::io(path, source))?
        .ok_or_else(|| Error::InstanceBusy {
            name: instance.name.clone(),
        })
}

pub fn hold_client(paths: &Paths, instance: &Instance, client: &str) -> Result<FileLock> {
    let path = paths.instance_client_lock(&instance.id, client)?;
    if let Some(clients) = path.parent() {
        fs::create_dir_all(clients).map_err(|source| Error::io(clients, source))?;
    }

    FileLock::try_exclusive(&path)
        .map_err(|source| Error::io(path, source))?
        .ok_or_else(|| Error::ClientRunning {
            name: instance.name.clone(),
            client: client.to_owned(),
        })
}

/// The game cannot be launched while the returned lock is held.
pub fn require_stopped(paths: &Paths, instance: &Instance) -> Result<FileLock> {
    let path = paths.instance_running_lock(&instance.id);
    match FileLock::try_exclusive(&path) {
        Ok(Some(lock)) => Ok(lock),
        Ok(None) => {
            hold_while_running(paths, instance)?;
            Err(Error::InstanceRunning {
                name: instance.name.clone(),
            })
        }
        Err(source) => Err(Error::io(path, source)),
    }
}

/// Multiple running instances can share a managed Java runtime.
pub fn hold_runtime(paths: &Paths, component: &str) -> Result<FileLock> {
    kiri_fs::safe_segment(component)?;
    let runtimes = paths.runtimes();
    fs::create_dir_all(&runtimes).map_err(|source| Error::io(&runtimes, source))?;
    let path = paths.runtime_lock(component);
    FileLock::try_shared(&path)
        .map_err(|source| Error::io(path, source))?
        .ok_or_else(|| Error::RuntimeInUse {
            component: component.to_owned(),
        })
}

/// Ensures no live instance is using this managed runtime and prevents new launches until dropped.
pub fn require_runtime_unused(paths: &Paths, component: &str) -> Result<FileLock> {
    kiri_fs::safe_segment(component)?;
    if has_live_run_using_runtime(paths, component)? {
        return Err(Error::RuntimeInUse {
            component: component.to_owned(),
        });
    }

    let runtimes = paths.runtimes();
    fs::create_dir_all(&runtimes).map_err(|source| Error::io(&runtimes, source))?;
    let path = paths.runtime_lock(component);
    match FileLock::try_exclusive(&path) {
        Ok(Some(lock)) => Ok(lock),
        Ok(None) => Err(Error::RuntimeInUse {
            component: component.to_owned(),
        }),
        Err(source) => Err(Error::io(path, source)),
    }
}

pub fn is_runtime_in_use(paths: &Paths, component: &str) -> Result<bool> {
    kiri_fs::safe_segment(component)?;
    if has_live_run_using_runtime(paths, component)? {
        return Ok(true);
    }

    let path = paths.runtime_lock(component);
    if !path.exists() {
        return Ok(false);
    }

    match FileLock::try_exclusive(&path) {
        Ok(Some(_)) => Ok(false),
        Ok(None) => Ok(true),
        Err(source) => Err(Error::io(path, source)),
    }
}

fn has_live_run_using_runtime(paths: &Paths, component: &str) -> Result<bool> {
    Ok(crate::running::list(paths)?
        .iter()
        .any(|run| run.java_runtime.as_deref() == Some(component)))
}
