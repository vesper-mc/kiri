use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, File},
    hash::{BuildHasher, RandomState},
    io,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use kiri_fs::FileLock;
use kiri_meta::side::Side;
use kiri_registry::PersistedRegistry;
#[cfg(unix)]
use rustix::{
    io::Errno,
    process::{Pid, Signal, kill_process, kill_process_group},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::{
    error::{Error, Result},
    instance::{Instance, InstanceId},
    paths::Paths,
    registry::instance::InstanceRegistry,
};

static RUN_COUNTER: AtomicU64 = AtomicU64::new(0);
#[cfg(unix)]
const POLL_INTERVAL: Duration = Duration::from_millis(25);
#[cfg(unix)]
const KILL_WAIT: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RunId(String);

impl RunId {
    pub fn generate() -> Self {
        let sequence = RUN_COUNTER.fetch_add(1, Ordering::Relaxed);
        Self(format!("{:016x}", RandomState::new().hash_one(sequence)))
    }

    pub fn parse(text: &str) -> Option<Self> {
        let valid = !text.starts_with('.')
            && !text.is_empty()
            && text
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
        valid.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for RunId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Serialize for RunId {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for RunId {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).ok_or_else(|| de::Error::custom("invalid run id"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StartedProcess {
    Java,
    Wrapper,
}

impl StartedProcess {
    pub fn of(instance: &Instance) -> Self {
        if instance.wrapper_command.is_empty() {
            Self::Java
        } else {
            Self::Wrapper
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningInstance {
    pub id: RunId,
    pub instance_id: InstanceId,
    pub instance: String,
    pub side: Side,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pgid: Option<u32>,
    pub process: StartedProcess,
    pub background: bool,
    pub started_at: u64,
    pub game_directory: PathBuf,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output_log: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub java_runtime: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StopOutcome {
    pub run: RunningInstance,
    pub forced: bool,
}

pub fn hold_run_lock(paths: &Paths, id: &RunId) -> Result<FileLock> {
    let runs = paths.runs();
    fs::create_dir_all(&runs).map_err(|source| Error::io(&runs, source))?;
    let lock_path = paths.run_lock(id);
    FileLock::exclusive(&lock_path).map_err(|source| Error::io(lock_path, source))
}

pub fn register(paths: &Paths, run: &RunningInstance) -> Result<()> {
    let runs = paths.runs();
    fs::create_dir_all(&runs).map_err(|source| Error::io(&runs, source))?;
    let json_path = paths.run_json(&run.id);
    kiri_fs::write(&json_path, serde_json::to_vec_pretty(run)?)
        .map_err(|source| Error::io(json_path, source))
}

/// Removes foreground run metadata only once the run lock is free.
pub fn unregister(paths: &Paths, run: &RunningInstance) {
    let lock_path = paths.run_lock(&run.id);
    if !lock_path.exists() {
        let _ = remove_if_present(&paths.run_json(&run.id));
        return;
    }

    if let Ok(Some(_lock)) = FileLock::try_exclusive(&lock_path) {
        let _ = remove_if_present(&paths.run_json(&run.id));
        let _ = remove_if_present(&lock_path);
    }
}

pub fn is_alive(paths: &Paths, run: &RunningInstance) -> Result<bool> {
    let lock_path = paths.run_lock(&run.id);
    #[cfg(unix)]
    {
        if !lock_path.exists() {
            return Ok(false);
        }

        match FileLock::try_exclusive(&lock_path) {
            Ok(None) => Ok(true),
            Ok(Some(_)) => Ok(false),
            Err(source) => Err(Error::io(lock_path, source)),
        }
    }
    #[cfg(windows)]
    {
        if lock_path.exists() {
            match FileLock::try_exclusive(&lock_path) {
                Ok(None) => return Ok(true),
                Ok(Some(_)) => {}
                Err(source) => return Err(Error::io(lock_path, source)),
            }
        }

        if run.background {
            return Ok(windows_pid_alive(run.pid));
        }

        Ok(false)
    }
    #[cfg(not(any(unix, windows)))]
    {
        if !lock_path.exists() {
            return Ok(false);
        }

        match FileLock::try_exclusive(&lock_path) {
            Ok(None) => Ok(true),
            Ok(Some(_)) => Ok(false),
            Err(source) => Err(Error::io(lock_path, source)),
        }
    }
}

#[cfg(windows)]
fn windows_pid_alive(pid: u32) -> bool {
    let Ok(output) = std::process::Command::new("tasklist")
        .args(["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"])
        .output()
    else {
        return false;
    };
    let text = String::from_utf8_lossy(&output.stdout);
    let quoted = format!("\"{pid}\"");
    text.lines().any(|line| line.contains(&quoted))
}

pub fn list(paths: &Paths) -> Result<Vec<RunningInstance>> {
    let runs_dir = paths.runs();
    let listing = match fs::read_dir(&runs_dir) {
        Ok(listing) => listing,
        Err(source) if source.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(source) => return Err(Error::io(runs_dir, source)),
    };

    let names: BTreeMap<InstanceId, String> = InstanceRegistry::load(paths)
        .ok()
        .map(|registry| {
            registry
                .entries()
                .iter()
                .map(|instance| (instance.id.clone(), instance.name.clone()))
                .collect()
        })
        .unwrap_or_default();

    let mut runs = Vec::new();
    for entry in listing {
        let entry = entry.map_err(|source| Error::io(&runs_dir, source))?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }

        let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) else {
            continue;
        };
        let Some(id) = RunId::parse(stem) else {
            continue;
        };

        let Ok(mut run) = read_run(&path) else {
            prune_broken(paths, &id, &path);
            continue;
        };
        if is_alive(paths, &run)? {
            if let Some(current_name) = names.get(&run.instance_id) {
                run.instance.clone_from(current_name);
            }
            runs.push(run);
        } else {
            prune_run(paths, &run);
        }
    }

    runs.sort_by(|left, right| {
        (
            left.started_at,
            left.instance.to_ascii_lowercase(),
            left.client.as_deref().unwrap_or("").to_ascii_lowercase(),
            left.pid,
        )
            .cmp(&(
                right.started_at,
                right.instance.to_ascii_lowercase(),
                right.client.as_deref().unwrap_or("").to_ascii_lowercase(),
                right.pid,
            ))
    });
    Ok(runs)
}

pub async fn stop(
    paths: &Paths,
    run: &RunningInstance,
    force: bool,
    patience: Duration,
) -> Result<StopOutcome> {
    #[cfg(unix)]
    {
        let lock_path = paths.run_lock(&run.id);
        if !lock_path.exists() {
            prune_run(paths, run);
            return Ok(StopOutcome {
                run: run.clone(),
                forced: false,
            });
        }

        if FileLock::try_exclusive(&lock_path)
            .map_err(|source| Error::io(&lock_path, source))?
            .is_some()
        {
            prune_run(paths, run);
            return Ok(StopOutcome {
                run: run.clone(),
                forced: false,
            });
        }

        if force {
            signal_run(run, Signal::KILL)
                .map_err(|source| Error::io(paths.run_json(&run.id), source))?;
            let _ = wait_lock_free(&lock_path, KILL_WAIT).await;
            prune_run(paths, run);
            return Ok(StopOutcome {
                run: run.clone(),
                forced: true,
            });
        }

        signal_run(run, Signal::TERM)
            .map_err(|source| Error::io(paths.run_json(&run.id), source))?;
        let forced = if wait_lock_free(&lock_path, patience).await? {
            false
        } else {
            signal_run(run, Signal::KILL)
                .map_err(|source| Error::io(paths.run_json(&run.id), source))?;
            let _ = wait_lock_free(&lock_path, KILL_WAIT).await;
            true
        };
        prune_run(paths, run);
        Ok(StopOutcome {
            run: run.clone(),
            forced,
        })
    }
    #[cfg(windows)]
    {
        let _ = (force, patience);
        let _ = tokio::process::Command::new("taskkill")
            .args(["/PID", &run.pid.to_string(), "/T", "/F"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .await;
        prune_run(paths, run);
        Ok(StopOutcome {
            run: run.clone(),
            forced: true,
        })
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (force, patience);
        prune_run(paths, run);
        Ok(StopOutcome {
            run: run.clone(),
            forced: false,
        })
    }
}

pub fn cleanup_instance(paths: &Paths, instance_id: &InstanceId) {
    let _ = fs::remove_dir_all(paths.last_run_logs_dir(instance_id));
}

pub fn cleanup_client(paths: &Paths, instance_id: &InstanceId, client: &str) {
    if let Ok(path) = paths.last_run_log(instance_id, Some(client)) {
        let _ = fs::remove_file(path);
    }
}

fn read_run(path: &Path) -> Result<RunningInstance> {
    let mut contents = Vec::new();
    io::Read::read_to_end(
        &mut File::open(path).map_err(|source| Error::io(path, source))?,
        &mut contents,
    )
    .map_err(|source| Error::io(path, source))?;
    Ok(serde_json::from_slice(&contents)?)
}

fn prune_broken(paths: &Paths, id: &RunId, json_path: &Path) {
    let lock_path = paths.run_lock(id);
    let can_remove =
        !lock_path.exists() || FileLock::try_exclusive(&lock_path).ok().flatten().is_some();
    if can_remove {
        let _ = remove_if_present(json_path);
        let _ = remove_if_present(&lock_path);
    }
}

fn prune_run(paths: &Paths, run: &RunningInstance) {
    if let Some(source) = &run.output_log
        && source.is_file()
        && let Ok(destination) = paths.last_run_log(&run.instance_id, run.client.as_deref())
    {
        archive_log(source, &destination);
    }

    let _ = remove_if_present(&paths.run_json(&run.id));
    let _ = remove_if_present(&paths.run_lock(&run.id));
}

fn archive_log(source: &Path, destination: &Path) {
    if let Some(parent) = destination.parent()
        && fs::create_dir_all(parent).is_err()
    {
        return;
    }

    if fs::rename(source, destination).is_ok() {
        return;
    }

    if fs::copy(source, destination).is_ok() {
        let _ = fs::remove_file(source);
    }
}

fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

#[cfg(unix)]
fn signal_run(run: &RunningInstance, signal: Signal) -> io::Result<()> {
    let sent = if let Some(pgid) = run.pgid.and_then(to_pid) {
        kill_process_group(pgid, signal)
    } else if let Some(pid) = to_pid(run.pid) {
        kill_process(pid, signal)
    } else {
        Ok(())
    };
    match sent {
        Err(Errno::SRCH) => Ok(()),
        sent => Ok(sent?),
    }
}

#[cfg(unix)]
async fn wait_lock_free(lock_path: &Path, limit: Duration) -> Result<bool> {
    let deadline = tokio::time::Instant::now() + limit;
    loop {
        if !lock_path.exists() {
            return Ok(true);
        }

        if FileLock::try_exclusive(lock_path)
            .map_err(|source| Error::io(lock_path, source))?
            .is_some()
        {
            return Ok(true);
        }

        if tokio::time::Instant::now() >= deadline {
            return Ok(false);
        }

        tokio::time::sleep(POLL_INTERVAL).await;
    }
}

#[cfg(unix)]
fn to_pid(id: u32) -> Option<Pid> {
    Pid::from_raw(id.cast_signed())
}
