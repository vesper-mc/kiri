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
