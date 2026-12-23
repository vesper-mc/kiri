use std::{
    error, fmt,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    mem::DropGuard,
    path::{Component, Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
const MAX_TEMP_ATTEMPTS: usize = 16;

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
    match replaced.trim_matches(['.', ' ']) {
        "" => "_".to_owned(),
        name => name.to_owned(),
    }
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
    copy_dir_with(source.as_ref(), target.as_ref(), &|from, to| {
        fs::copy(from, to).map(|_| ())
    })
}

pub fn copy_dir_with(
    source: &Path,
    target: &Path,
    copy_file: &impl Fn(&Path, &Path) -> io::Result<()>,
) -> io::Result<()> {
    fs::create_dir_all(target)?;
    for entry in fs::read_dir(source)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        let from = entry.path();
        let to = target.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_with(&from, &to, copy_file)?;
        } else if file_type.is_symlink() {
            copy_symlink(&from, &to)?;
        } else {
            copy_file(&from, &to)?;
        }
    }

    Ok(())
}

fn copy_symlink(from: &Path, to: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    }

    #[cfg(not(unix))]
    {
        if from.is_file() {
            fs::copy(from, to).map(|_| ())
        } else {
            Ok(())
        }
    }
}

pub struct FileLock {
    _file: File,
}

impl FileLock {
    pub fn exclusive(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = open_lock_file(path.as_ref())?;
        file.lock()?;
        Ok(Self { _file: file })
    }

    pub fn shared(path: impl AsRef<Path>) -> io::Result<Self> {
        let file = open_lock_file(path.as_ref())?;
        file.lock_shared()?;
        Ok(Self { _file: file })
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
