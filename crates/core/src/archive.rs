use std::{
    borrow::Cow,
    fs::{self, File},
    io,
    mem::DropGuard,
    path::Path,
};

use zip::{
    CompressionMethod, ZipArchive, ZipWriter, read::ZipFile, result::ZipError,
    write::SimpleFileOptions,
};

use crate::error::{Error, Result};

#[derive(Default)]
pub(crate) struct ArchiveEntries {
    pub(crate) files: Vec<String>,
    pub(crate) empty_dirs: Vec<String>,
}

pub(crate) fn collect_directory(root: &Path, dir: &Path, out: &mut ArchiveEntries) -> Result<()> {
    let mut entries = fs::read_dir(dir)
        .map_err(|source| Error::io(dir, source))?
        .collect::<io::Result<Vec<_>>>()
        .map_err(|source| Error::io(dir, source))?;
    entries.sort_by_key(fs::DirEntry::file_name);

    let at_root = dir == root;
    let mut has_children = false;
    for entry in entries {
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        if file_type.is_symlink() {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            has_children = true;
            collect_directory(root, &path, out)?;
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

pub(crate) fn write_archive(root: &Path, entries: &ArchiveEntries, output: &Path) -> Result<()> {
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

    for directory in &entries.empty_dirs {
        writer
            .add_directory(format!("{directory}/"), options)
            .map_err(zip_error)?;
    }

    for relative in &entries.files {
        let source_path = root.join(relative);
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
    Ok(())
}

pub(crate) fn open_archive(
    path: &Path,
    what: &'static str,
    name: &str,
) -> Result<ZipArchive<File>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(Error::NotFound {
                what,
                name: name.to_owned(),
            });
        }
        Err(source) => return Err(Error::io(path, source)),
    };
    ZipArchive::new(file).map_err(|source| Error::Zip {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn validate_archive_entries(
    archive: &mut ZipArchive<File>,
    archive_path: &Path,
    target_dir: &Path,
) -> Result<()> {
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|source| zip_error(archive_path, source))?;
        if entry.is_symlink() {
            continue;
        }

        let name = entry_name(&entry, archive_path)?;
        let relative = name.trim_end_matches('/');
        if !relative.is_empty() {
            kiri_fs::safe_join(target_dir, relative)?;
        }
    }

    Ok(())
}

pub(crate) fn extract_archive_entries(
    archive: &mut ZipArchive<File>,
    archive_path: &Path,
    prefix: &str,
    staging_dir: &Path,
) -> Result<usize> {
    let mut files = 0;
    for index in 0..archive.len() {
        let mut entry = archive
            .by_index(index)
            .map_err(|source| zip_error(archive_path, source))?;
        if entry.is_symlink() {
            continue;
        }

        let name = entry_name(&entry, archive_path)?;
        let Some(relative) = name.strip_prefix(prefix) else {
            continue;
        };
        if entry.is_dir() {
            let trimmed = relative.trim_end_matches('/');
            if !trimmed.is_empty() {
                let target = kiri_fs::safe_join(staging_dir, trimmed)?;
                fs::create_dir_all(&target).map_err(|source| Error::io(target, source))?;
            }

            continue;
        }

        let target = kiri_fs::safe_join(staging_dir, relative)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        let mut out = File::create(&target).map_err(|source| Error::io(&target, source))?;
        io::copy(&mut entry, &mut out).map_err(|source| Error::io(&target, source))?;
        files += 1;
    }

    Ok(files)
}

fn entry_name(entry: &ZipFile<'_, File>, archive_path: &Path) -> Result<String> {
    entry
        .name()
        .map(Cow::into_owned)
        .map_err(|source| zip_error(archive_path, source))
}

fn zip_error(archive_path: &Path, source: ZipError) -> Error {
    Error::Zip {
        path: archive_path.to_path_buf(),
        source,
    }
}
