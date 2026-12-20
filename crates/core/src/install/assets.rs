use std::{
    borrow::Cow,
    fs, io,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use kiri_meta::assets::{AssetIndex, AssetObject};
use kiri_net::download::Download;

use crate::{
    error::{Error, Result},
    paths::Paths,
};

const PREFIX_LENGTH: usize = 2;

pub fn downloads<'a>(
    index: &'a AssetIndex,
    paths: &Paths,
    resources_url: &str,
) -> Result<Vec<Download<'a>>> {
    index
        .objects
        .values()
        .map(|object| {
            let prefix = hash_prefix(object)?;
            Ok(Download {
                url: Cow::Owned(format!("{resources_url}/{prefix}/{}", object.hash)),
                path: paths.asset_object(prefix, &object.hash),
                sha1: Some(&object.hash),
                size: Some(object.size),
            })
        })
        .collect()
}

pub fn lay_out_by_name(index: &AssetIndex, paths: &Paths, directory: &Path) -> Result<()> {
    lay_out_by_name_until(index, paths, directory, &AtomicBool::new(false))
}

pub(crate) fn lay_out_by_name_until(
    index: &AssetIndex,
    paths: &Paths,
    directory: &Path,
    cancelled: &AtomicBool,
) -> Result<()> {
    index.objects.iter().try_for_each(|(name, object)| {
        if cancelled.load(Ordering::Relaxed) {
            return Err(Error::io(
                directory,
                io::Error::new(io::ErrorKind::Interrupted, "cancelled"),
            ));
        }

        let source = paths.asset_object(hash_prefix(object)?, &object.hash);
        let target = kiri_fs::safe_join(directory, name)?;
        link_or_copy(&source, &target, object.size).map_err(|error| Error::io(target, error))
    })
}

fn hash_prefix(object: &AssetObject) -> Result<&str> {
    if object.hash.len() < PREFIX_LENGTH
        || !object.hash.bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(Error::InvalidAssetHash {
            hash: object.hash.clone(),
        });
    }

    Ok(&object.hash[..PREFIX_LENGTH])
}

fn link_or_copy(source: &Path, target: &Path, size: u64) -> io::Result<()> {
    if fs::metadata(target).is_ok_and(|metadata| metadata.is_file() && metadata.len() == size) {
        return Ok(());
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }

    kiri_fs::link_or_copy(source, target)
}
