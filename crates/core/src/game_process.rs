use std::{
    io,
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

    /// The process kiri started: a wrapper when the instance has one. `None` once it has been waited for.
    pub fn id(&self) -> Option<u32> {
        self.child.id()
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
