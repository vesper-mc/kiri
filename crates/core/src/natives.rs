use std::{
    fs::{self, File},
    io,
    path::Path,
};

use zip::ZipArchive;

use crate::error::{Error, Result};

/// Skips directories, entries below an excluded prefix and files already extracted
/// with the same size.
pub fn extract(jar: &Path, destination: &Path, excluded_prefixes: &[String]) -> Result<()> {
    let zip_error = |source| Error::Zip {
        path: jar.to_path_buf(),
        source,
    };
    let mut archive = ZipArchive::new(File::open(jar).map_err(|source| Error::io(jar, source))?)
        .map_err(zip_error)?;

    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).map_err(zip_error)?;
        let Some(relative) = entry.enclosed_name() else {
            continue;
        };
        let excluded = excluded_prefixes
            .iter()
            .any(|prefix| relative.starts_with(prefix));
        if entry.is_dir() || excluded {
            continue;
        }

        let target = destination.join(relative);
        let up_to_date = fs::metadata(&target).is_ok_and(|metadata| metadata.len() == entry.size());
        if !up_to_date {
            write_entry(&mut entry, &target).map_err(|source| Error::io(&target, source))?;
        }
    }

    Ok(())
}

fn write_entry(entry: &mut impl io::Read, target: &Path) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }

    io::copy(entry, &mut File::create(target)?).map(drop)
}
