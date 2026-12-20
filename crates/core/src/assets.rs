use std::{borrow::Cow, fs, io, path::Path};

use kiri_meta::assets::{AssetIndex, AssetObject};

use crate::{
    download::Download,
    error::{Error, Result},
    paths::{self, Paths},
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

/// Places each object under its name inside `directory`, for versions that read assets by name.
pub fn lay_out_by_name(index: &AssetIndex, paths: &Paths, directory: &Path) -> Result<()> {
    index.objects.iter().try_for_each(|(name, object)| {
        let source = paths.asset_object(hash_prefix(object)?, &object.hash);
        let target = paths::safe_join(directory, name)?;
        link_or_copy(&source, &target, object.size).map_err(|error| Error::io(target, error))
    })
}

fn hash_prefix(object: &AssetObject) -> Result<&str> {
    object
        .hash
        .get(..PREFIX_LENGTH)
        .ok_or_else(|| Error::InvalidAssetHash {
            hash: object.hash.clone(),
        })
}

fn link_or_copy(source: &Path, target: &Path, size: u64) -> io::Result<()> {
    if fs::metadata(target).is_ok_and(|metadata| metadata.len() == size) {
        return Ok(());
    }

    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }

    let _ = fs::remove_file(target);
    fs::hard_link(source, target).or_else(|_| fs::copy(source, target).map(drop))
}
