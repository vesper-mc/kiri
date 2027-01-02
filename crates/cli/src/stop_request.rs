use std::{io, process};

use tokio::sync::{Mutex, MutexGuard};

use crate::shell::terminal;

pub const TIME_LIMIT_REACHED: i32 = 124;
pub const INTERRUPTED: i32 = 130;
pub const TERMINATED: i32 = 143;

static GAME: Mutex<()> = Mutex::const_new(());

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StopRequest {
    Interrupt,
    Terminate,
}

/// Whoever holds a `StopRequests` has to stop the game: the rest of kiri ignores requests meanwhile.
pub struct StopRequests {
    #[cfg(unix)]
    interrupt: tokio::signal::unix::Signal,
    #[cfg(unix)]
    terminate: tokio::signal::unix::Signal,
    #[cfg(windows)]
    interrupt: tokio::signal::windows::CtrlC,
    _game: MutexGuard<'static, ()>,
}

impl StopRequests {
    #[cfg(unix)]
    pub async fn take_over() -> io::Result<Self> {
        use tokio::signal::unix::{SignalKind, signal};

        Ok(Self {
            interrupt: signal(SignalKind::interrupt())?,
            terminate: signal(SignalKind::terminate())?,
            _game: GAME.lock().await,
        })
    }

    #[cfg(windows)]
    pub async fn take_over() -> io::Result<Self> {
        Ok(Self {
            interrupt: tokio::signal::windows::ctrl_c()?,
            _game: GAME.lock().await,
        })
    }

    pub async fn next(&mut self) -> StopRequest {
        #[cfg(unix)]
        tokio::select! {
            _ = self.interrupt.recv() => StopRequest::Interrupt,
            _ = self.terminate.recv() => StopRequest::Terminate,
        }

        #[cfg(windows)]
        {
            self.interrupt.recv().await;
            StopRequest::Interrupt
        }
    }
}

pub async fn interrupted_without_game() {
    let _ = tokio::signal::ctrl_c().await;
    let _no_game = GAME.lock().await;
}

#[cfg(unix)]
pub fn exit_when_terminated_without_game() -> io::Result<()> {
    use tokio::signal::unix::{SignalKind, signal};

    let mut terminate = signal(SignalKind::terminate())?;
    tokio::spawn(async move {
        terminate.recv().await;
        let _no_game = GAME.lock().await;
        exit_terminated();
    });
    Ok(())
}

#[cfg(windows)]
pub fn exit_when_terminated_without_game() -> io::Result<()> {
    Ok(())
}

pub fn exit_terminated() -> ! {
    terminal::restore();
    process::exit(TERMINATED)
}
