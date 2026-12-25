#[cfg(unix)]
use std::os::fd::OwnedFd;
use std::{
    error, fmt,
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, Write},
    mem::DropGuard,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
const MAX_TEMP_ATTEMPTS: usize = 16;
const WINDOWS_DEVICES: &[&str] = &["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];
const NUMBERED_WINDOWS_DEVICES: &[&str] = &["COM", "LPT"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnsafePath {
    pub path: String,
}

impl fmt::Display for UnsafePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unsafe path: {}", self.path)
    }
}

impl error::Error for UnsafePath {}

pub fn safe_join(root: &Path, relative: &str) -> Result<PathBuf, UnsafePath> {
    let safe = !relative.is_empty()
        && !relative.contains(['\\', '\0'])
        && Path::new(relative)
            .components()
            .all(|component| matches!(component, Component::Normal(_)));
    if safe {
        Ok(root.join(relative))
    } else {
        Err(UnsafePath {
            path: relative.to_owned(),
        })
    }
}

pub fn safe_segment(segment: &str) -> Result<&str, UnsafePath> {
    let safe = !segment.is_empty()
        && !segment.starts_with('.')
        && !segment.contains(['/', '\\', '\0'])
        && !segment.contains("..");
    if safe {
        Ok(segment)
    } else {
        Err(UnsafePath {
            path: segment.to_owned(),
        })
    }
}

/// Keeps the text readable while making it a valid file name on every platform.
pub fn to_file_name(text: &str) -> String {
    let replaced = text.replace(|c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c), "-");
    let name = replaced.trim_matches(['.', ' ']);
    let stem = name.split('.').next().unwrap_or(name);
    if name.is_empty() || is_windows_device(stem.trim_end()) {
        format!("{stem}_{}", &name[stem.len()..])
    } else {
        name.to_owned()
    }
}

fn is_windows_device(stem: &str) -> bool {
    let is_numbered = |device: &&str| {
        stem.split_at_checked(device.len())
            .is_some_and(|(prefix, number)| {
                let mut digits = number.chars();
                prefix.eq_ignore_ascii_case(device)
                    && matches!(digits.next(), Some('0'..='9' | '¹' | '²' | '³'))
                    && digits.next().is_none()
            })
    };
    WINDOWS_DEVICES
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device))
        || NUMBERED_WINDOWS_DEVICES.iter().any(is_numbered)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileManager {
    root: PathBuf,
}

impl FileManager {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Self { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn get(&self, segments: impl IntoIterator<Item = impl AsRef<Path>>) -> PathBuf {
        let mut path = self.root.clone();
        path.extend(segments);
        path
    }

    pub fn mk_file(
        &self,
        segments: impl IntoIterator<Item = impl AsRef<Path>>,
    ) -> io::Result<PathBuf> {
        let file = self.get(segments);
        if let Some(parent) = file.parent() {
            fs::create_dir_all(parent)?;
        }

        OpenOptions::new().create(true).append(true).open(&file)?;
        Ok(file)
    }

    pub fn mkdirs(
        &self,
        segments: impl IntoIterator<Item = impl AsRef<Path>>,
    ) -> io::Result<PathBuf> {
        let directory = self.get(segments);
        fs::create_dir_all(&directory)?;
        Ok(directory)
    }

    pub fn relative(&self, path: impl AsRef<Path>) -> Self {
        Self::new(self.root.join(path))
    }
}

pub fn with_suffix(file: &Path, suffix: &str) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(suffix);
    PathBuf::from(path)
}

pub fn temp_path(file: &Path, tag: &str) -> PathBuf {
    with_suffix(
        file,
        &format!(".{tag}.{}.{}", std::process::id(), next_temp_id()),
    )
}

pub fn sync_parent_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        let parent = match path.parent() {
            Some(dir) if !dir.as_os_str().is_empty() => dir,
            _ => Path::new("."),
        };
        File::open(parent)?.sync_all()?;
    }

    #[cfg(not(unix))]
    let _ = path;

    Ok(())
}

pub fn write(file: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
    write_bytes(file.as_ref(), contents.as_ref(), false)
}

pub fn write_private(file: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
    write_bytes(file.as_ref(), contents.as_ref(), true)
}

pub fn write_reader(file: impl AsRef<Path>, reader: &mut impl io::Read) -> io::Result<u64> {
    let file = file.as_ref();
    let (path, mut out) = create_temp(file, "tmp", false)?;
    let tmp = DropGuard::new(path, |tmp| {
        let _ = fs::remove_file(tmp);
    });

    let written = io::copy(reader, &mut out)?;
    out.sync_all()?;
    drop(out);

    fs::rename(&*tmp, file)?;
    DropGuard::dismiss(tmp);
    let _ = sync_parent_dir(file);
    Ok(written)
}

pub fn link_or_copy(source: impl AsRef<Path>, target: impl AsRef<Path>) -> io::Result<()> {
    let source = source.as_ref();
    let target = target.as_ref();
    let tmp = DropGuard::new(temp_path(target, "tmp"), |tmp| {
        let _ = fs::remove_file(tmp);
    });

    if fs::hard_link(source, &*tmp).is_err() {
        let mut input = File::open(source)?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&*tmp)?;
        io::copy(&mut input, &mut output)?;
        output.sync_all()?;
    }

    fs::rename(&*tmp, target)?;
    drop(tmp);
    let _ = sync_parent_dir(target);
    Ok(())
}

pub fn copy_dir(source: impl AsRef<Path>, target: impl AsRef<Path>) -> io::Result<()> {
    copy_dir_with(source.as_ref(), target.as_ref(), &|_| false, &|from, to| {
        fs::copy(from, to).map(|_| ())
    })
}

/// `skip` gets paths relative to `source`.
pub fn copy_dir_with(
    source: &Path,
    target: &Path,
    skip: &impl Fn(&Path) -> bool,
    copy_file: &impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    copy_tree(source, source, target, skip, copy_file)
}

fn copy_tree(
    root: &Path,
    source: &Path,
    target: &Path,
    skip: &impl Fn(&Path) -> bool,
    copy_file: &impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let from = entry.path();
        if skip(from.strip_prefix(root).unwrap_or(&from)) {
            continue;
        }

        let file_type = entry.file_type()?;
        let to = target.join(entry.file_name());
        if file_type.is_dir() {
            copy_tree(root, &from, &to, skip, copy_file)?;
        } else if file_type.is_symlink() {
            copy_symlink(root, &from, &to)?;
        } else {
            copy_file(&from, &to)?;
        }
    }

    Ok(())
}

#[cfg(unix)]
fn copy_symlink(root: &Path, from: &Path, to: &Path) -> io::Result<()> {
    let link = fs::read_link(from)?;
    let directory = from.parent().unwrap_or(root);
    let link = if link.is_relative() && leaves_root(root, directory, &link) {
        std::path::absolute(directory.join(link))?
    } else {
        link
    };
    std::os::unix::fs::symlink(link, to)
}

#[cfg(not(unix))]
fn copy_symlink(_: &Path, from: &Path, to: &Path) -> io::Result<()> {
    if from.is_file() {
        fs::copy(from, to).map(|_| ())
    } else {
        Ok(())
    }
}

#[cfg(unix)]
fn leaves_root(root: &Path, directory: &Path, link: &Path) -> bool {
    let depth = directory
        .strip_prefix(root)
        .map_or(0, |inside| inside.components().count());
    link.components()
        .try_fold(depth, |depth, component| match component {
            Component::ParentDir => depth.checked_sub(1),
            Component::Normal(_) => Some(depth + 1),
            _ => Some(depth),
        })
        .is_none()
}

pub struct FileLock {
    #[cfg_attr(not(unix), expect(dead_code))]
    file: File,
}

impl FileLock {
    pub fn exclusive(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = open_lock_file(path.as_ref())?;
        file.lock()?;
        Ok(Self { file })
    }

    pub fn shared(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = open_lock_file(path.as_ref())?;
        file.lock_shared()?;
        Ok(Self { file })
    }

    pub fn try_exclusive(path: impl AsRef<Path>) -> io::Result<Option<Self>> {
        Self::acquired(open_lock_file(path.as_ref())?, File::try_lock)
    }

    pub fn try_shared(path: impl AsRef<Path>) -> io::Result<Option<Self>> {
        Self::acquired(open_lock_file(path.as_ref())?, File::try_lock_shared)
    }

    /// Processes started while the descriptor is open keep the lock until they exit.
    #[cfg(unix)]
    pub fn inheritable(&self) -> io::Result<OwnedFd> {
        Ok(rustix::io::dup(&self.file)?)
    }

    fn acquired(
        file: File,
        try_lock: fn(&File) -> Result<(), TryLockError>,
    ) -> io::Result<Option<Self>> {
        match try_lock(&file) {
            Ok(()) => Ok(Some(Self { file })),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(source)) => Err(source),
        }
    }
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
}

#[cfg(unix)]
pub fn replace_symlink(target: impl AsRef<Path>, link: impl AsRef<Path>) -> io::Result<()> {
    let target = target.as_ref();
    let link = link.as_ref();
    if fs::read_link(link).is_ok_and(|existing| existing == target) {
        return Ok(());
    }

    let tmp = DropGuard::new(temp_path(link, "lnk"), |tmp| {
        let _ = fs::remove_file(tmp);
    });
    std::os::unix::fs::symlink(target, &*tmp)?;
    fs::rename(&*tmp, link)?;
    DropGuard::dismiss(tmp);
    let _ = sync_parent_dir(link);
    Ok(())
}

pub fn move_aside(file: impl AsRef<Path>) -> io::Result<PathBuf> {
    let file = file.as_ref();
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let broken = with_suffix(file, &format!(".broken-{millis}-{}", next_temp_id()));
    fs::rename(file, &broken)?;
    let _ = sync_parent_dir(file);
    Ok(broken)
}

fn next_temp_id() -> u64 {
    TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
}

fn write_bytes(file: &Path, contents: &[u8], private: bool) -> io::Result<()> {
    let (path, mut out) = create_temp(file, "tmp", private)?;
    let tmp = DropGuard::new(path, |tmp| {
        let _ = fs::remove_file(tmp);
    });

    out.write_all(contents)?;
    out.sync_all()?;
    drop(out);

    fs::rename(&*tmp, file)?;
    DropGuard::dismiss(tmp);
    let _ = sync_parent_dir(file);
    Ok(())
}

fn create_temp(file: &Path, tag: &str, private: bool) -> io::Result<(PathBuf, File)> {
    let mut attempt = 0;
    loop {
        let path = temp_path(file, tag);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        if private {
            use std::os::unix::fs::OpenOptionsExt;

            options.mode(0o600);
        }

        #[cfg(not(unix))]
        let _ = private;

        match options.open(&path) {
            Ok(out) => return Ok((path, out)),
            Err(error)
                if error.kind() == io::ErrorKind::AlreadyExists
                    && attempt + 1 < MAX_TEMP_ATTEMPTS =>
            {
                attempt += 1;
            }
            Err(error) => return Err(error),
        }
    }
}
