use std::{
    borrow::Cow,
    collections::HashSet,
    fs::{self, File},
    io::{self, Read, Write},
    mem::DropGuard,
    path::{Path, PathBuf},
};

use futures_util::{StreamExt, TryStreamExt, stream};
use kiri_meta::{
    loader::Loader,
    mrpack::{
        FORMAT_VERSION, GAME_MINECRAFT, INDEX_FILENAME, MrpackFile, MrpackHashes, MrpackIndex,
    },
};
use kiri_net::{
    download::{Download, download_file},
    event::{Event, EventSender},
};
use reqwest::Client;
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

use crate::{
    error::{Error, Result},
    manifest::ModManifest,
    store::{Store, hash_file},
};

const CONCURRENT_DOWNLOADS: usize = 16;
const SHARED_DIRS: &[&str] = &["mods/", "resourcepacks/", "shaderpacks/"];
const OVERRIDES_PREFIX: &str = "overrides/";
const CLIENT_OVERRIDES_PREFIX: &str = "client-overrides/";
const EXCLUDED_TOP_LEVEL: &[&str] = &[
    "saves",
    "logs",
    "crash-reports",
    "screenshots",
    "backups",
    "downloads",
    ".fabric",
    ".mixin.out",
    "natives",
    "resources",
    "usercache.json",
    "usernamecache.json",
    "realms_persistence.json",
    "launcher_profiles.json",
];
const EXCLUDED_FILENAMES: &[&str] = &[".DS_Store", "Thumbs.db"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModpackInfo {
    pub index: MrpackIndex,
    pub mc_version: String,
    pub loader: Option<Loader>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportOutcome {
    pub index: MrpackIndex,
    pub downloaded_files: usize,
    pub override_files: usize,
}

#[derive(Clone, Debug)]
pub struct ExportOptions<'a> {
    pub name: &'a str,
    pub version_id: &'a str,
    pub summary: Option<&'a str>,
    pub game_version: &'a str,
    pub loader: Option<&'a Loader>,
    pub game_dir: &'a Path,
    pub manifest_path: &'a Path,
    pub output: &'a Path,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportOutcome {
    pub remote_files: usize,
    pub override_files: usize,
}

struct PlannedFile {
    target: PathBuf,
    download_path: PathBuf,
    urls: Vec<String>,
    sha1: String,
    file_size: u64,
}

struct OverrideEntry {
    archive_path: String,
    relative_path: String,
}

pub fn inspect(archive_path: &Path) -> Result<ModpackInfo> {
    let mut archive = open_archive(archive_path)?;
    let mut entry = archive
        .by_name(INDEX_FILENAME)
        .map_err(|_| Error::invalid_modpack(format!("missing {INDEX_FILENAME}")))?;
    let mut contents = String::new();
    entry
        .read_to_string(&mut contents)
        .map_err(|source| Error::io(archive_path, source))?;
    drop(entry);

    let index: MrpackIndex = serde_json::from_str(&contents)?;
    if index.format_version != FORMAT_VERSION {
        return Err(Error::invalid_modpack(format!(
            "unsupported formatVersion {}",
            index.format_version
        )));
    }

    if index.game != GAME_MINECRAFT {
        return Err(Error::invalid_modpack(format!(
            "unsupported game {}",
            index.game
        )));
    }

    let mc_version = index
        .minecraft_version()
        .ok_or_else(|| Error::invalid_modpack("missing minecraft dependency"))?
        .to_owned();
    let loader = index
        .loader()
        .map_err(|error| Error::invalid_modpack(error.to_string()))?;

    Ok(ModpackInfo {
        index,
        mc_version,
        loader,
    })
}

pub async fn import(
    http: &Client,
    archive_path: &Path,
    game_dir: &Path,
    store: &Store,
    events: &EventSender,
) -> Result<ImportOutcome> {
    let archive_buf = archive_path.to_path_buf();
    let game_dir_buf = game_dir.to_path_buf();
    let info = tokio::task::spawn_blocking(move || inspect(&archive_buf))
        .await
        .map_err(|source| Error::io(archive_path, io::Error::other(source)))??;

    let planned = plan_downloads(&info.index.files, &game_dir_buf, store)?;

    let archive_for_check = archive_path.to_path_buf();
    let game_dir_for_check = game_dir.to_path_buf();
    tokio::task::spawn_blocking(move || {
        let mut archive = open_archive(&archive_for_check)?;
        validate_override_entries(&mut archive, &archive_for_check, &game_dir_for_check)
    })
    .await
    .map_err(|source| Error::io(archive_path, io::Error::other(source)))??;

    let _held = store.hold()?;
    let total_size: u64 = planned.iter().map(|file| file.file_size).sum();
    let _ = events.send(Event::DownloadsPlanned {
        files: planned.len(),
        total_size,
    });
    stream::iter(&planned)
        .map(|file| download_with_fallback(http, file, events))
        .buffer_unordered(CONCURRENT_DOWNLOADS)
        .try_collect::<()>()
        .await?;

    let archive_for_extract = archive_path.to_path_buf();
    let game_dir_for_extract = game_dir.to_path_buf();
    let override_files = tokio::task::spawn_blocking(move || {
        extract_overrides(&archive_for_extract, &game_dir_for_extract)
    })
    .await
    .map_err(|source| Error::io(archive_path, io::Error::other(source)))??;

    Ok(ImportOutcome {
        index: info.index,
        downloaded_files: planned.len(),
        override_files,
    })
}

pub fn export(options: &ExportOptions<'_>) -> Result<ExportOutcome> {
    let manifest = ModManifest::load(options.manifest_path)?;
    let (files, remote_paths) = collect_remote_files(&manifest, options.game_dir)?;
    let mut overrides = Vec::new();
    if options.game_dir.is_dir() {
        collect_override_files(
            options.game_dir,
            options.game_dir,
            &remote_paths,
            &mut overrides,
        )?;
    }

    let index = MrpackIndex {
        format_version: FORMAT_VERSION,
        game: GAME_MINECRAFT.to_owned(),
        version_id: options.version_id.to_owned(),
        name: options.name.to_owned(),
        summary: options.summary.map(str::to_owned),
        files,
        dependencies: MrpackIndex::dependencies_for(options.game_version, options.loader),
    };
    let remote_files = index.files.len();
    let override_files = overrides.len();

    write_archive(options.output, &index, options.game_dir, &overrides)?;
    Ok(ExportOutcome {
        remote_files,
        override_files,
    })
}

fn open_archive(path: &Path) -> Result<ZipArchive<File>> {
    let file = File::open(path).map_err(|source| Error::io(path, source))?;
    ZipArchive::new(file).map_err(|source| Error::Zip {
        path: path.to_path_buf(),
        source,
    })
}

fn plan_downloads(
    files: &[MrpackFile],
    game_dir: &Path,
    store: &Store,
) -> Result<Vec<PlannedFile>> {
    let mut seen = HashSet::new();
    let mut planned = Vec::new();
    for file in files {
        if !file.is_client_included() {
            continue;
        }

        let target = kiri_fs::safe_join(game_dir, &file.path)?;
        if file.downloads.is_empty() {
            return Err(Error::invalid_modpack(format!(
                "file {} has no download URLs",
                file.path
            )));
        }

        if seen.insert(target.clone()) {
            let is_shared = SHARED_DIRS.iter().any(|dir| file.path.starts_with(dir))
                && (file.path.ends_with(".jar") || file.path.ends_with(".zip"));
            planned.push(PlannedFile {
                download_path: if is_shared {
                    store.path(&file.hashes.sha1)?
                } else {
                    target.clone()
                },
                target,
                urls: file.downloads.clone(),
                sha1: file.hashes.sha1.clone(),
                file_size: file.file_size,
            });
        }
    }

    Ok(planned)
}

async fn download_with_fallback(
    http: &Client,
    file: &PlannedFile,
    events: &EventSender,
) -> Result<()> {
    let mut last_error = None;
    for url in &file.urls {
        let download = Download {
            url: Cow::Borrowed(url),
            path: file.download_path.clone(),
            sha1: Some(&file.sha1),
            size: Some(file.file_size),
        };
        match download_file(http, &download, events).await {
            Ok(()) => return link_into_place(file),
            Err(error) => {
                tracing::warn!(%error, url = %url, path = %file.target.display(), "download mirror failed");
                last_error = Some(error);
            }
        }
    }

    match last_error {
        Some(error) => Err(error.into()),
        None => Err(Error::invalid_modpack("file has no download URLs")),
    }
}

fn link_into_place(file: &PlannedFile) -> Result<()> {
    if file.download_path == file.target {
        return Ok(());
    }

    if let Some(parent) = file.target.parent() {
        fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
    }

    kiri_fs::link_or_copy(&file.download_path, &file.target)
        .map_err(|source| Error::io(&file.target, source))
}

fn validate_override_entries(
    archive: &mut ZipArchive<File>,
    archive_path: &Path,
    game_dir: &Path,
) -> Result<()> {
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        let name = entry.name().map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        let relative = name
            .strip_prefix(OVERRIDES_PREFIX)
            .or_else(|| name.strip_prefix(CLIENT_OVERRIDES_PREFIX));
        let Some(relative) = relative else {
            continue;
        };
        if relative.is_empty() || entry.is_dir() || entry.is_symlink() {
            continue;
        }

        kiri_fs::safe_join(game_dir, relative)?;
    }

    Ok(())
}

fn extract_overrides(archive_path: &Path, game_dir: &Path) -> Result<usize> {
    let mut archive = open_archive(archive_path)?;
    let mut common = Vec::new();
    let mut client = Vec::new();
    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        if entry.is_dir() || entry.is_symlink() {
            continue;
        }

        let name = entry.name().map_err(|source| Error::Zip {
            path: archive_path.to_path_buf(),
            source,
        })?;
        if let Some(relative) = name.strip_prefix(OVERRIDES_PREFIX) {
            if !relative.is_empty() {
                let relative_path = relative.to_owned();
                common.push(OverrideEntry {
                    archive_path: name.into_owned(),
                    relative_path,
                });
            }
        } else if let Some(relative) = name.strip_prefix(CLIENT_OVERRIDES_PREFIX)
            && !relative.is_empty()
        {
            let relative_path = relative.to_owned();
            client.push(OverrideEntry {
                archive_path: name.into_owned(),
                relative_path,
            });
        }
    }

    let mut written = HashSet::new();
    for item in common.into_iter().chain(client) {
        let target = kiri_fs::safe_join(game_dir, &item.relative_path)?;
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }

        let mut entry = archive
            .by_name(&item.archive_path)
            .map_err(|source| Error::Zip {
                path: archive_path.to_path_buf(),
                source,
            })?;
        kiri_fs::write_reader(&target, &mut entry).map_err(|source| Error::io(&target, source))?;
        written.insert(item.relative_path);
    }

    Ok(written.len())
}

fn collect_remote_files(
    manifest: &ModManifest,
    game_dir: &Path,
) -> Result<(Vec<MrpackFile>, HashSet<String>)> {
    let mods_dir = game_dir.join("mods");
    let mut files = Vec::new();
    let mut remote_paths = HashSet::new();
    for entry in manifest.entries() {
        let Some(url) = entry
            .modrinth
            .as_ref()
            .and_then(|source| source.url.as_ref())
        else {
            continue;
        };
        let filename = kiri_fs::safe_segment(&entry.filename)?;
        let path = mods_dir.join(filename);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !metadata.is_file() || metadata.file_type().is_symlink() {
            continue;
        }

        let hash = hash_file(&path)?;
        if !hash.sha1.eq_ignore_ascii_case(&entry.sha1) {
            continue;
        }

        let relative = format!("mods/{filename}");
        files.push(MrpackFile {
            path: relative.clone(),
            hashes: MrpackHashes {
                sha1: hash.sha1,
                sha512: Some(hash.sha512),
            },
            env: None,
            downloads: vec![url.clone()],
            file_size: hash.size,
        });
        remote_paths.insert(relative);
    }

    Ok((files, remote_paths))
}

fn collect_override_files(
    root: &Path,
    dir: &Path,
    remote_paths: &HashSet<String>,
    out: &mut Vec<String>,
) -> Result<()> {
    let mut entries = fs::read_dir(dir)
        .map_err(|source| Error::io(dir, source))?
        .collect::<io::Result<Vec<_>>>()
        .map_err(|source| Error::io(dir, source))?;
    entries.sort_by_key(fs::DirEntry::file_name);

    let at_root = dir == root;
    for entry in entries {
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(entry.path(), source))?;
        if file_type.is_symlink() {
            continue;
        }

        let name = entry.file_name();
        let Some(name_str) = name.to_str() else {
            continue;
        };
        if at_root && EXCLUDED_TOP_LEVEL.contains(&name_str) {
            continue;
        }

        let path = entry.path();
        if file_type.is_dir() {
            collect_override_files(root, &path, remote_paths, out)?;
            continue;
        }

        if !file_type.is_file() {
            continue;
        }

        if EXCLUDED_FILENAMES.contains(&name_str) || name_str.ends_with(".log") {
            continue;
        }

        let Ok(relative) = path.strip_prefix(root) else {
            continue;
        };
        let normalized = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        if !remote_paths.contains(&normalized) {
            out.push(normalized);
        }
    }

    Ok(())
}

fn write_archive(
    output: &Path,
    index: &MrpackIndex,
    game_dir: &Path,
    overrides: &[String],
) -> Result<()> {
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

    let index_bytes = serde_json::to_vec_pretty(index)?;
    writer
        .start_file(INDEX_FILENAME, options)
        .map_err(zip_error)?;
    writer
        .write_all(&index_bytes)
        .map_err(|source| Error::io(&*tmp, source))?;

    for relative in overrides {
        let source_path = game_dir.join(relative);
        let archive_path = format!("{OVERRIDES_PREFIX}{relative}");
        writer
            .start_file(archive_path, options)
            .map_err(zip_error)?;
        let mut source =
            File::open(&source_path).map_err(|source| Error::io(&source_path, source))?;
        io::copy(&mut source, &mut writer).map_err(|source| Error::io(&*tmp, source))?;
    }

    let file = writer.finish().map_err(zip_error)?;
    file.sync_all().map_err(|source| Error::io(&*tmp, source))?;
    drop(file);
    fs::rename(&*tmp, output).map_err(|source| Error::io(output, source))?;
    DropGuard::dismiss(tmp);
    let _ = kiri_fs::sync_parent_dir(output);
    Ok(())
}
