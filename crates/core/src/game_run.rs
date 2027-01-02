use std::{
    fs,
    mem::{self, DropGuard},
    path::PathBuf,
    process::Stdio,
};

use kiri_fs::FileLock;

use crate::{
    error::{Error, Result},
    game_lock::{hold_client, hold_runtime, hold_runtimes, hold_while_running},
    game_process::GameProcess,
    instance::Instance,
    java,
    launch::LaunchCommand,
    launcher::java_executable_of,
    paths::Paths,
    running::{self, RunId, RunningInstance, StartedProcess},
    time::unix_seconds,
};

/// Keeps the instance and every Java runtime from being changed while its launch is prepared.
pub struct ReservedRun {
    paths: Paths,
    instance: Instance,
    client: Option<String>,
    id: RunId,
    locks: Vec<FileLock>,
    _runtimes: FileLock,
    lock_file: DropGuard<PathBuf, fn(PathBuf)>,
}

type Registration = (Paths, RunningInstance);

pub struct StartedGame {
    pub process: GameProcess,
    registration: DropGuard<Registration, fn(Registration)>,
}

impl ReservedRun {
    pub fn new(paths: &Paths, instance: &Instance, client: Option<&str>) -> Result<Self> {
        let running = hold_while_running(paths, instance)?;
        let client_lock = client
            .map(|client| hold_client(paths, instance, client))
            .transpose()?;
        let runtimes = hold_runtimes(paths)?;
        let id = RunId::generate();
        let run_lock = running::hold_run_lock(paths, &id)?;
        let remove_file: fn(PathBuf) = |path| {
            let _ = fs::remove_file(path);
        };
        Ok(Self {
            lock_file: DropGuard::new(paths.run_lock(&id), remove_file),
            locks: [running]
                .into_iter()
                .chain(client_lock)
                .chain([run_lock])
                .collect(),
            _runtimes: runtimes,
            paths: paths.clone(),
            instance: instance.clone(),
            client: client.map(str::to_owned),
            id,
        })
    }

    pub fn start(mut self, command: &LaunchCommand, output: fn() -> Stdio) -> Result<StartedGame> {
        let java_runtime = self.hold_runtime(command)?;
        let locks = mem::take(&mut self.locks);
        let process = GameProcess::spawn(command, locks, output)
            .map_err(|source| Error::cannot_start(command, source))?;
        let pid = process.id().expect("a process that was not waited for");
        let record = RunningInstance {
            pgid: process.group_id(),
            ..self.record(command, pid, java_runtime)
        };
        running::register(&self.paths, &record)?;
        DropGuard::dismiss(self.lock_file);
        let unregister: fn(Registration) = |(paths, record)| running::unregister(&paths, &record);
        Ok(StartedGame {
            process,
            registration: DropGuard::new((self.paths, record), unregister),
        })
    }

    pub fn start_background(mut self, command: &LaunchCommand) -> Result<RunningInstance> {
        let java_runtime = self.hold_runtime(command)?;
        let locks = mem::take(&mut self.locks);
        let output_log = self.paths.run_log(&self.id);
        let process = GameProcess::spawn_background(command, locks, &output_log)
            .map_err(|source| Error::cannot_start(command, source))?;
        let record = RunningInstance {
            pgid: process.group_id(),
            background: true,
            output_log: Some(output_log),
            ..self.record(command, process.pid(), java_runtime)
        };
        running::register(&self.paths, &record)?;
        DropGuard::dismiss(self.lock_file);
        process.detach();
        Ok(record)
    }

    fn hold_runtime(&mut self, command: &LaunchCommand) -> Result<Option<String>> {
        let executable = java_executable_of(&self.instance, command);
        let component = java::managed_component_of(&self.paths, &executable);
        if let Some(component) = &component {
            self.locks.push(hold_runtime(&self.paths, component)?);
        }

        Ok(component)
    }

    fn record(
        &self,
        command: &LaunchCommand,
        pid: u32,
        java_runtime: Option<String>,
    ) -> RunningInstance {
        RunningInstance {
            id: self.id.clone(),
            instance_id: self.instance.id.clone(),
            instance: self.instance.name.clone(),
            side: self.instance.side,
            client: self.client.clone(),
            pid,
            pgid: None,
            process: StartedProcess::of(&self.instance),
            background: false,
            started_at: unix_seconds(),
            game_directory: command.working_directory.clone(),
            output_log: None,
            java_runtime,
        }
    }
}

impl StartedGame {
    pub fn record(&self) -> &RunningInstance {
        &self.registration.1
    }
}
