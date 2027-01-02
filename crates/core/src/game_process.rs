#[cfg(unix)]
use std::sync::{Mutex, PoisonError};
use std::{
    fs::{self, OpenOptions},
    io,
    path::Path,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use kiri_fs::FileLock;
#[cfg(unix)]
use rustix::{
    io::Errno,
    process::{Pid, Signal, kill_process, kill_process_group, test_kill_process_group},
};
use tokio::{
    process::{Child, ChildStderr, ChildStdout, Command},
    time::timeout,
};

use crate::launch::LaunchCommand;

#[cfg(unix)]
const GROUP_POLL_INTERVAL: Duration = Duration::from_millis(50);
#[cfg(unix)]
static SPAWN_LOCK: Mutex<()> = Mutex::new(());

pub struct GameProcess {
    child: Child,
    #[cfg(unix)]
    group: Option<Pid>,
    _running: Vec<FileLock>,
}

impl GameProcess {
    /// On Unix the game keeps `running` locked even when it outlives kiri.
    pub fn spawn(
        command: &LaunchCommand,
        running: Vec<FileLock>,
        output: fn() -> Stdio,
    ) -> io::Result<Self> {
        let mut process = Command::new(&command.executable);
        process
            .args(&command.arguments)
            .envs(&command.env)
            .current_dir(&command.working_directory)
            .stdout(output())
            .stderr(output())
            .kill_on_drop(true);
        #[cfg(unix)]
        {
            let _spawn = SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
            let _inherited = running
                .iter()
                .map(FileLock::inheritable)
                .collect::<io::Result<Vec<_>>>()?;
            let leads_group = !io::IsTerminal::is_terminal(&io::stdin());
            if leads_group {
                process.process_group(0);
            }

            let child = process.spawn()?;
            let group = child.id().filter(|_| leads_group).and_then(to_pid);
            Ok(Self {
                child,
                group,
                _running: running,
            })
        }

        #[cfg(not(unix))]
        Ok(Self {
            child: process.spawn()?,
            _running: running,
        })
    }

    /// On Unix the game keeps `running` locked even when it outlives kiri.
    pub fn spawn_background(
        command: &LaunchCommand,
        running: Vec<FileLock>,
        output_log: &Path,
    ) -> io::Result<BackgroundProcess> {
        if let Some(parent) = output_log.parent() {
            fs::create_dir_all(parent)?;
        }

        let stdout_file = OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(output_log)?;
        let stderr_file = stdout_file.try_clone()?;

        let mut process = Command::new(&command.executable);
        process
            .args(&command.arguments)
            .envs(&command.env)
            .current_dir(&command.working_directory)
            .stdin(Stdio::null())
            .stdout(Stdio::from(stdout_file))
            .stderr(Stdio::from(stderr_file))
            .kill_on_drop(false);
        #[cfg(unix)]
        {
            let _spawn = SPAWN_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
            let _inherited = running
                .iter()
                .map(FileLock::inheritable)
                .collect::<io::Result<Vec<_>>>()?;
            process.process_group(0);
            let child = process.spawn()?;
            let pid = child
                .id()
                .ok_or_else(|| io::Error::other("spawned background process has no pid"))?;
            Ok(BackgroundProcess {
                child: Some(child),
                pid,
                pgid: Some(pid),
                _running: running,
            })
        }

        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;

            const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            process.creation_flags(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW);
            let child = process.spawn()?;
            let pid = child
                .id()
                .ok_or_else(|| io::Error::other("spawned background process has no pid"))?;
            Ok(BackgroundProcess {
                child: Some(child),
                pid,
                pgid: None,
                _running: running,
            })
        }

        #[cfg(not(any(unix, windows)))]
        {
            let child = process.spawn()?;
            let pid = child
                .id()
                .ok_or_else(|| io::Error::other("spawned background process has no pid"))?;
            Ok(BackgroundProcess {
                child: Some(child),
                pid,
                pgid: None,
                _running: running,
            })
        }
    }

    /// The process kiri started: a wrapper when the instance has one. `None` once it has been waited for.
    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    pub fn group_id(&self) -> Option<u32> {
        #[cfg(unix)]
        {
            self.group
                .map(|pid| pid.as_raw_nonzero().get().cast_unsigned())
        }

        #[cfg(not(unix))]
        {
            None
        }
    }

    pub fn take_stdout(&mut self) -> Option<ChildStdout> {
        self.child.stdout.take()
    }

    pub fn take_stderr(&mut self) -> Option<ChildStderr> {
        self.child.stderr.take()
    }

    pub async fn wait(&mut self) -> io::Result<ExitStatus> {
        self.child.wait().await
    }

    /// Asks the game to exit (except on Windows, which cannot) and kills it after `patience`.
    pub async fn stop(&mut self, patience: Duration) -> io::Result<ExitStatus> {
        #[cfg(unix)]
        self.signal(Signal::TERM)?;
        match timeout(patience, self.wait_for_group()).await {
            Ok(status) => status,
            Err(_) => self.kill().await,
        }
    }

    pub async fn kill(&mut self) -> io::Result<ExitStatus> {
        #[cfg(unix)]
        self.signal(Signal::KILL)?;
        #[cfg(not(unix))]
        if self.child.id().is_some() {
            self.child.start_kill()?;
        }

        self.wait().await
    }

    async fn wait_for_group(&mut self) -> io::Result<ExitStatus> {
        let status = self.wait().await?;
        #[cfg(unix)]
        if let Some(group) = self.group {
            while test_kill_process_group(group).is_ok() {
                tokio::time::sleep(GROUP_POLL_INTERVAL).await;
            }
        }

        Ok(status)
    }

    #[cfg(unix)]
    fn signal(&self, signal: Signal) -> io::Result<()> {
        let sent = match (self.group, self.child.id().and_then(to_pid)) {
            (Some(group), _) => kill_process_group(group, signal),
            (None, Some(child)) => kill_process(child, signal),
            (None, None) => Ok(()),
        };
        match sent {
            Err(Errno::SRCH) => Ok(()),
            sent => Ok(sent?),
        }
    }
}

#[cfg(unix)]
fn to_pid(id: u32) -> Option<Pid> {
    Pid::from_raw(id.cast_signed())
}

pub struct BackgroundProcess {
    child: Option<Child>,
    pid: u32,
    pgid: Option<u32>,
    _running: Vec<FileLock>,
}

impl BackgroundProcess {
    pub fn pid(&self) -> u32 {
        self.pid
    }

    pub fn group_id(&self) -> Option<u32> {
        self.pgid
    }

    pub fn detach(mut self) {
        if let Some(mut child) = self.child.take() {
            tokio::spawn(async move {
                let _ = child.wait().await;
            });
        }
    }
}

impl Drop for BackgroundProcess {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            #[cfg(unix)]
            if let Some(pgid) = self.pgid.and_then(to_pid) {
                let _ = kill_process_group(pgid, Signal::KILL);
            }

            let _ = child.start_kill();
        }
    }
}
