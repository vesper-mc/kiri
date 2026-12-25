use std::{
    fs::{self, File, Permissions},
    io,
    os::{fd::AsRawFd, unix::fs::PermissionsExt},
    path::{Path, PathBuf},
    process,
};

use tokio::net::{UnixListener, UnixStream};

const VARIABLE: &str = "KIRI_CONSOLE_SOCKET";

pub struct ConsoleSocket {
    listener: UnixListener,
    file: PathBuf,
}

impl ConsoleSocket {
    pub fn open(game_directory: &Path) -> io::Result<Self> {
        let file = game_directory.join(file_name());
        match fs::remove_file(&file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }

        let socket = Self {
            listener: bind(&file, game_directory)?,
            file,
        };
        fs::set_permissions(&socket.file, Permissions::from_mode(0o600))?;
        Ok(socket)
    }

    /// The socket is named relative to the game directory, where the game runs.
    pub fn env(&self) -> (String, String) {
        (VARIABLE.to_owned(), file_name())
    }

    pub async fn accept(self) -> io::Result<UnixStream> {
        self.listener.accept().await.map(|(stream, _)| stream)
    }
}

fn bind(file: &Path, directory: &Path) -> io::Result<UnixListener> {
    match UnixListener::bind(file) {
        Err(error) if is_too_long(&error) => {
            let directory = File::open(directory)?;
            let short = format!("/proc/self/fd/{}/{}", directory.as_raw_fd(), file_name());
            UnixListener::bind(short)
        }
        bound => bound,
    }
}

fn is_too_long(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::InvalidInput
}

fn file_name() -> String {
    format!(".kiri-console-{}", process::id())
}

impl Drop for ConsoleSocket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.file);
    }
}
