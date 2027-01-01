use std::{
    fs, future,
    io::{self, IsTerminal, Write},
    mem::DropGuard,
    path::{Path, PathBuf},
    process::{ExitStatus, Stdio},
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use kiri_auth::account::{Account, Session};
#[cfg(unix)]
use kiri_core::launch::console::ConsoleSocket;
use kiri_core::{
    client,
    dedicated_server::{eula, log::ReadyWatcher},
    game_lock::{hold_client, hold_runtime, hold_while_running},
    game_process::GameProcess,
    instance::Instance,
    java,
    launch::{LaunchCommand, LaunchOptions},
    launcher::{self, Launcher},
    paths::Paths,
    registry::instance::InstanceRegistry,
    running::{self, RunId, RunningInstance, StartedProcess},
    time::{StopWatch, truncate_to_millis, unix_seconds},
};
use kiri_fs::FileLock;
use kiri_meta::side::Side;
use kiri_registry::PersistedRegistry;
use serde::Serialize;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    sync::{mpsc::unbounded_channel, oneshot},
    task::JoinSet,
    time::{sleep, timeout},
};

#[cfg(unix)]
use crate::console;
use crate::{
    command::action::{InstanceAdd, LoaderChoice},
    command::confirm::confirm,
    command::install::{StatusOutput, require_version, spawn_summary},
    command::instance,
    command::launch_flags::LaunchFlags,
    command::launch_info::LaunchInfo,
    command::login,
    command::registry::find,
    console::commands::GameFiles,
    console::prompt::ConsolePrompt,
    context::Context,
    stop_request::{self, INTERRUPTED, StopRequest, StopRequests, TIME_LIMIT_REACHED},
    theme::{Style, Theme},
    ui::game_log::GameLogFormatter,
    ui::json::{self, path_string},
    ui::render::{render_redacted, render_styled},
};

#[cfg(unix)]
const SIGNAL_EXIT_BASE: i32 = 128;
pub(crate) const EXIT_PATIENCE: Duration = Duration::from_secs(30);

enum StopCause {
    Request(StopRequest),
    TimeLimit,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DryRunJson<'a> {
    instance: &'a str,
    executable: String,
    arguments: &'a [String],
    working_directory: String,
    env: &'a std::collections::BTreeMap<String, String>,
}

#[derive(Serialize)]
struct ServerReady {
    event: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    port: Option<u16>,
}

pub async fn run(context: &Context, version: Option<String>, flags: &LaunchFlags) -> Result<i32> {
    let version = require_version(context, version).await?;
    let mut instances = InstanceRegistry::load(context.paths())?;
    match instances.entries().get(&version) {
        Some(existing) if existing.version == version => {}
        Some(existing) => bail!(
            "instance {version} already exists with version {}; use `launch {version}`",
            existing.version
        ),
        None if flags.offline => {
            bail!("instance {version} is not installed; run without --offline to download it")
        }
        None => {
            let arguments = InstanceAdd {
                name: version.clone(),
                version: Some(version.clone()),
                loader: LoaderChoice::Vanilla,
                side: Side::Client,
            };
            let status = if flags.reserves_stdout(context.is_json()) {
                StatusOutput::Stderr
            } else {
                StatusOutput::Stdout
            };
            instance::add(context, &mut instances, arguments, status).await?;
        }
    }

    launch(context, &version, flags).await
}

pub async fn launch(context: &Context, name: &str, flags: &LaunchFlags) -> Result<i32> {
    let preparation = StopWatch::new();
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, name)?;
    let mut effective = instance.clone();
    if effective.max_memory_mib.is_none() {
        effective.max_memory_mib = context.config().default_memory_mib;
    }

    let theme = context.theme().current();
    let session = if instance.side.is_server() {
        if let Some(flag) = flags.for_clients_only() {
            bail!("{flag} cannot be used with a server");
        }

        if !flags.dry_run {
            require_eula(&context.paths().instance_game_dir(&instance.id), &theme)?;
        }

        None
    } else {
        Some(player_session(context, flags).await?)
    };
    let mut run_lock_guard = None;
    let running = if flags.dry_run {
        None
    } else {
        let (run_id, locks) = hold_locks(context, instance, flags)?;
        run_lock_guard = Some(DropGuard::new(
            (context.paths().clone(), run_id.clone()),
            |(paths, id)| {
                let _ = fs::remove_file(paths.run_lock(&id));
            },
        ));
        Some((run_id, locks))
    };
    let options = LaunchOptions {
        game_directory: client_directory(context, instance, flags).await?,
        ..flags.options.clone()
    };

    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let launcher =
        Launcher::new(context.client()?, context.paths(), &events).with_offline(flags.offline);
    let prepared = match &session {
        Some(session) => launcher.prepare(&effective, session, &options).await,
        None => launcher.prepare_server(&effective, &options).await,
    };
    drop(events);
    let command = prepared?;
    let java_exe = launcher::java_executable_of(instance, &command);
    let java_runtime = java::managed_component_of(context.paths(), &java_exe);
    let summary = summary.await?;
    if summary.downloaded_files > 0 {
        let style = Style::stderr(&theme);
        eprintln!(
            "{}{}{}{}{}{}",
            style.muted("downloaded "),
            style.accent(&summary.downloaded_files.to_string()),
            style.muted(" files ("),
            style.accent(&format!("{:.1}", summary.downloaded_mib())),
            style.muted(" MiB"),
            style.muted(")"),
        );
    }

    let Some((run_id, mut running)) = running else {
        if context.is_json() {
            json::print(&DryRunJson {
                instance: &instance.name,
                executable: path_string(&command.executable),
                arguments: &command.arguments,
                working_directory: path_string(&command.working_directory),
                env: &command.env,
            })?;
        } else {
            println!(
                "{}",
                render_styled(&command, &theme, io::stdout().is_terminal())
            );
        }
        return Ok(0);
    };
    if let Some(component) = &java_runtime {
        running.push(hold_runtime(context.paths(), component)?);
    }
    let run_lock_guard = run_lock_guard.expect("run lock guard is set when running");

    if tracing::enabled!(tracing::Level::TRACE) {
        let secret = session
            .as_ref()
            .filter(|session| session.user_type == "msa")
            .map(|session| session.access_token.as_str());
        tracing::trace!(command = %render_redacted(&command, secret), "launch command");
    }

    let style = Style::stderr(&theme);
    if let Some(session) = &session
        && session.user_type == "legacy"
    {
        eprintln!(
            "{} {}",
            style.warning("playing offline as"),
            style.accent(&session.name),
        );
    }

    if flags.background {
        let output_log = context.paths().run_log(&run_id);
        let process = GameProcess::spawn_background(&command, running, &output_log)
            .with_context(|| format!("cannot start {}", command.executable.display()))?;
        let pid = process.pid();
        let record = RunningInstance {
            id: run_id.clone(),
            instance_id: instance.id.clone(),
            instance: instance.name.clone(),
            side: instance.side,
            client: flags.client.clone(),
            pid,
            pgid: process.group_id(),
            process: StartedProcess::of(instance),
            background: true,
            started_at: unix_seconds(),
            game_directory: command.working_directory.clone(),
            output_log: Some(output_log.clone()),
            java_runtime: java_runtime.clone(),
        };
        running::register(context.paths(), &record)?;
        DropGuard::dismiss(run_lock_guard);
        process.detach();

        let elapsed = preparation.elapsed();
        tracing::debug!(
            elapsed = ?truncate_to_millis(elapsed),
            pid,
            account = session.as_ref().map(|session| session.name.as_str()),
            user_type = session.as_ref().map(|session| session.user_type),
            arguments = command.arguments.len(),
            "started {} in background in {}",
            command.executable.display(),
            command.working_directory.display(),
        );
        if context.is_json() {
            eprintln!(
                "{} {} {}",
                style.info("launched"),
                style.accent(name),
                style.muted(&format!("in {:.1} s", elapsed.as_secs_f64())),
            );
            json::print(&LaunchInfo::background(
                instance,
                run_id.as_str(),
                pid,
                flags.client.as_deref(),
                &command.working_directory,
                &output_log,
            ))?;
        } else {
            let out_style = Style::stdout(&theme);
            let target = match &flags.client {
                Some(client) => format!(
                    "{} {}",
                    out_style.accent(name),
                    out_style.muted(&format!("(client {client})"))
                ),
                None => out_style.accent(name),
            };
            println!(
                "{} {} {} {}",
                out_style.info("launched"),
                target,
                out_style.muted(&format!("in {:.1} s", elapsed.as_secs_f64())),
                out_style.muted(&format!("(pid {pid})")),
            );
        }
        return Ok(0);
    }

    eprintln!(
        "{} {} {}",
        style.info("launched"),
        style.accent(name),
        style.muted(&format!("in {:.1} s", preparation.elapsed().as_secs_f64())),
    );
    tracing::debug!(
        elapsed = ?truncate_to_millis(preparation.elapsed()),
        account = session.as_ref().map(|session| session.name.as_str()),
        user_type = session.as_ref().map(|session| session.user_type),
        arguments = command.arguments.len(),
        "starting {} in {}",
        command.executable.display(),
        command.working_directory.display(),
    );
    let playtime = StopWatch::new();
    let code = run_game(
        command,
        run_id,
        running,
        run_lock_guard,
        instance,
        flags,
        context,
    )
    .await?;
    let elapsed = truncate_to_millis(playtime.elapsed());
    match code {
        0 => tracing::debug!(?elapsed, "game exited with code 0"),
        INTERRUPTED => tracing::debug!(?elapsed, "game interrupted"),
        TIME_LIMIT_REACHED => tracing::debug!(?elapsed, "game stopped at its time limit"),
        _ => tracing::warn!(?elapsed, "game exited with code {code}"),
    }

    Ok(code)
}

fn require_eula(game_directory: &Path, theme: &Theme) -> Result<()> {
    if eula::is_accepted(game_directory)? {
        return Ok(());
    }

    if !io::stdin().is_terminal() {
        bail!(
            "the server needs you to accept the Minecraft EULA ({}): launch it once in a terminal, or write eula=true to {}",
            eula::URL,
            eula::file(game_directory).display(),
        );
    }

    if !confirm(
        &format!("Do you accept the Minecraft EULA ({})?", eula::URL),
        theme,
    )? {
        bail!("the server does not run without the Minecraft EULA");
    }

    Ok(eula::accept(game_directory)?)
}

async fn player_session(context: &Context, flags: &LaunchFlags) -> Result<Session> {
    match flags.client.as_ref().or(flags.player.as_ref()) {
        Some(player) => Ok(Account::offline(player)?.session()),
        None => login::session(context, flags.dry_run, flags.offline).await,
    }
}

fn hold_locks(
    context: &Context,
    instance: &Instance,
    flags: &LaunchFlags,
) -> Result<(RunId, Vec<FileLock>)> {
    let running = hold_while_running(context.paths(), instance)?;
    let client = flags
        .client
        .as_ref()
        .map(|client| hold_client(context.paths(), instance, client))
        .transpose()?;
    let run_id = RunId::generate();
    let run_lock = running::hold_run_lock(context.paths(), &run_id)?;
    let locks = [running]
        .into_iter()
        .chain(client)
        .chain([run_lock])
        .collect();
    Ok((run_id, locks))
}

async fn client_directory(
    context: &Context,
    instance: &Instance,
    flags: &LaunchFlags,
) -> Result<Option<PathBuf>> {
    let Some(client) = &flags.client else {
        return Ok(None);
    };
    if flags.dry_run {
        let directory = context.paths().instance_client_dir(&instance.id, client)?;
        return Ok(Some(directory));
    }

    let paths = context.paths().clone();
    let instance = instance.clone();
    let client = client.clone();
    let directory =
        tokio::task::spawn_blocking(move || client::prepare_directory(&paths, &instance, &client))
            .await??;
    Ok(Some(directory))
}

async fn run_game(
    #[cfg_attr(not(unix), expect(unused_mut))] mut command: LaunchCommand,
    run_id: RunId,
    running: Vec<FileLock>,
    run_lock_guard: DropGuard<(Paths, RunId), impl FnOnce((Paths, RunId))>,
    instance: &Instance,
    flags: &LaunchFlags,
    context: &Context,
) -> Result<i32> {
    let theme = context.theme().current();
    let is_json = context.is_json();
    let reserves_stdout = flags.reserves_stdout(is_json);
    let color_stderr = io::stderr().is_terminal();
    let color_stdout = if reserves_stdout {
        color_stderr
    } else {
        io::stdout().is_terminal()
    };
    let announces_ready = is_json && instance.side.is_server();
    let output = if color_stdout || color_stderr || announces_ready {
        Stdio::piped
    } else if reserves_stdout {
        || Stdio::from(io::stderr())
    } else {
        Stdio::inherit
    };
    let mut requests = StopRequests::take_over().await?;
    let mut forwarding = JoinSet::new();
    let mut running_game: Option<oneshot::Sender<()>> = None;
    #[cfg(unix)]
    let socket = if flags.has_console() {
        let directory = &command.working_directory;
        let socket = ConsoleSocket::open(directory)
            .with_context(|| format!("cannot open a console in {}", directory.display()))?;
        command.env.extend([socket.env()]);
        Some(socket)
    } else {
        None
    };

    let unregister = DropGuard::new(None::<RunningInstance>, |record| {
        if let Some(record) = record {
            running::unregister(context.paths(), &record);
        }
    });
    let mut game = GameProcess::spawn(&command, running, output)
        .with_context(|| format!("cannot start {}", command.executable.display()))?;
    let pid = game.id().expect("a game that was not waited for");
    let record = RunningInstance {
        id: run_id,
        instance_id: instance.id.clone(),
        instance: instance.name.clone(),
        side: instance.side,
        client: flags.client.clone(),
        pid,
        pgid: game.group_id(),
        process: StartedProcess::of(instance),
        background: false,
        started_at: unix_seconds(),
        game_directory: command.working_directory.clone(),
        output_log: None,
        java_runtime: java::managed_component_of(
            context.paths(),
            &launcher::java_executable_of(instance, &command),
        ),
    };
    running::register(context.paths(), &record)?;
    DropGuard::dismiss(run_lock_guard);
    let mut unregister = unregister;
    *unregister = Some(record);

    if is_json {
        let info = LaunchInfo::new(instance, pid, &command.working_directory);
        json::print(&info)?;
    }

    #[cfg_attr(not(unix), expect(unused_variables))]
    let (mut prompt, commands) = if shows_prompt(flags, is_json) {
        let files = GameFiles::new(&command.working_directory);
        let (prompt, commands) = ConsolePrompt::open(&instance.name, files, theme.clone())?;
        (Some(prompt), Some(commands))
    } else {
        (None, None)
    };
    #[cfg(unix)]
    if let Some(socket) = socket {
        let (running, game_ended) = oneshot::channel();
        running_game = Some(running);
        let commands =
            commands.unwrap_or_else(|| console::read_lines(io::BufReader::new(io::stdin())));
        let answers: Box<dyn Write + Send> = match &prompt {
            Some(prompt) => Box::new(prompt.answer_writer()),
            None => Box::new(io::stdout()),
        };
        forwarding.spawn(console::connect(socket, commands, answers, game_ended));
    }

    let log_to = |sink: fn() -> Box<dyn Write + Send>| match &prompt {
        Some(prompt) => Box::new(prompt.text_writer()),
        None => sink(),
    };
    if let Some(stdout) = game.take_stdout() {
        let sink = log_to(if reserves_stdout {
            || Box::new(io::stderr())
        } else {
            || Box::new(io::stdout())
        });
        forwarding.spawn(forward_stream(
            stdout,
            sink,
            theme.clone(),
            color_stdout,
            false,
            announces_ready.then(ReadyWatcher::default),
        ));
    }

    if let Some(stderr) = game.take_stderr() {
        forwarding.spawn(forward_stream(
            stderr,
            log_to(|| Box::new(io::stderr())),
            theme.clone(),
            color_stderr,
            true,
            announces_ready.then(ReadyWatcher::default),
        ));
    }

    let finished = async {
        let status = game.wait().await?;
        running_game.take();
        finish_forwarding(&mut forwarding).await?;
        Ok(exit_code(status))
    };
    let cause = tokio::select! {
        biased;
        request = next_request(&mut requests, &mut prompt) => StopCause::Request(request),
        code = finished => {
            drop(game);
            drop(unregister);
            return code;
        }
        () = reach_limit(flags.time_limit) => StopCause::TimeLimit,
    };

    let notice = match cause {
        StopCause::Request(StopRequest::Interrupt) => {
            "stopping the game, press Ctrl-C again to kill it"
        }
        StopCause::Request(StopRequest::Terminate) => "stopping the game",
        StopCause::TimeLimit => "time limit reached, stopping the game",
    };
    match &prompt {
        Some(prompt) => prompt.print(theme.warning.wrap(notice)),
        None => eprintln!("{}", Style::stderr(&theme).warning(notice)),
    }

    let stopped = async {
        game.stop(EXIT_PATIENCE).await?;
        running_game.take();
        let _ = timeout(EXIT_PATIENCE, finish_forwarding(&mut forwarding)).await;
        io::Result::Ok(())
    };
    tokio::select! {
        result = stopped => result?,
        _ = next_request(&mut requests, &mut prompt) => {
            game.kill().await?;
        }
    }

    drop(prompt);
    drop(game);
    drop(unregister);
    match cause {
        StopCause::Request(StopRequest::Interrupt) => Ok(INTERRUPTED),
        StopCause::Request(StopRequest::Terminate) => stop_request::exit_terminated(),
        StopCause::TimeLimit => Ok(TIME_LIMIT_REACHED),
    }
}

async fn reach_limit(limit: Option<Duration>) {
    match limit {
        Some(limit) => sleep(limit).await,
        None => future::pending().await,
    }
}

fn shows_prompt(flags: &LaunchFlags, is_json: bool) -> bool {
    flags.has_console() && !is_json && io::stdin().is_terminal() && io::stdout().is_terminal()
}

async fn next_request(
    requests: &mut StopRequests,
    prompt: &mut Option<ConsolePrompt>,
) -> StopRequest {
    let interrupted = async {
        match prompt {
            Some(prompt) => prompt.interrupted().await,
            None => future::pending().await,
        }
    };
    tokio::select! {
        biased;
        request = requests.next() => request,
        () = interrupted => StopRequest::Interrupt,
    }
}

#[cfg(unix)]
fn exit_code(status: ExitStatus) -> i32 {
    use std::os::unix::process::ExitStatusExt;

    status
        .code()
        .or_else(|| status.signal().map(|signal| SIGNAL_EXIT_BASE + signal))
        .unwrap_or(1)
}

#[cfg(not(unix))]
fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

async fn finish_forwarding(forwarding: &mut JoinSet<io::Result<()>>) -> Result<()> {
    while let Some(forwarded) = forwarding.join_next().await {
        forwarded??;
    }

    Ok(())
}

async fn forward_stream<R: AsyncRead + Unpin, W: Write>(
    stream: R,
    mut sink: W,
    theme: Theme,
    colored: bool,
    is_stderr: bool,
    mut ready_watcher: Option<ReadyWatcher>,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut formatter = GameLogFormatter::new(&theme, colored, is_stderr);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        if reader.read_until(b'\n', &mut buffer).await? == 0 {
            return Ok(());
        }

        let line = String::from_utf8_lossy(&buffer);
        let formatted = formatter.format_line(&line);
        sink.write_all(formatted.as_bytes())?;
        sink.flush()?;
        if let Some(ready) = ready_watcher
            .as_mut()
            .and_then(|watcher| watcher.observe(&line))
        {
            let event = ServerReady {
                event: "ready",
                port: ready.port,
            };
            writeln!(io::stdout(), "{}", serde_json::to_string(&event)?)?;
        }
    }
}
