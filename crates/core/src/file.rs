use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    mem::DropGuard,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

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
