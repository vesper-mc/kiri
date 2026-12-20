use std::{
    error, fmt,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    mem::DropGuard,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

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
        && !relative.contains('\\')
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

pub fn write(file: impl AsRef<Path>, contents: impl AsRef<[u8]>) -> io::Result<()> {
    let file = file.as_ref();
    let tmp = DropGuard::new(with_suffix(file, ".tmp"), |tmp| {
        let _ = fs::remove_file(tmp);
    });

    let mut out = File::create(&*tmp)?;
    out.write_all(contents.as_ref())?;
    out.sync_all()?;
    drop(out);

    fs::rename(&*tmp, file)?;
    DropGuard::dismiss(tmp);

    #[cfg(unix)]
    if let Some(parent) = file.parent() {
        let _ = File::open(parent).and_then(|dir| dir.sync_all());
    }

    Ok(())
}

pub fn move_aside(file: impl AsRef<Path>) -> io::Result<PathBuf> {
    let file = file.as_ref();
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let broken = with_suffix(file, &format!(".broken-{millis}"));
    fs::rename(file, &broken)?;
    Ok(broken)
}
