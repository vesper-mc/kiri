use std::{
    fmt::Display,
    future,
    io::{self, BufWriter, IsTerminal, Write},
    process::{ExitStatus, Stdio},
    time::Duration,
};

use anyhow::{Context as _, Result, bail};
use kiri_auth::account::Account;
#[cfg(unix)]
use kiri_core::launch::console::ConsoleSocket;
use kiri_core::{
    game_lock::hold_while_running,
    game_process::GameProcess,
    install::versions,
    instance::Instance,
    launch::LaunchCommand,
    launcher::Launcher,
    registry::instance::InstanceRegistry,
    time::{StopWatch, truncate_to_millis},
};
use kiri_fs::FileLock;
use kiri_loader::{fabric, forge, neoforge, quilt};
use kiri_registry::PersistedRegistry;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    sync::{mpsc::unbounded_channel, oneshot},
    task::JoinSet,
    time::timeout,
};

#[cfg(unix)]
use crate::console;
use crate::{
    command::account,
    command::action::{Action, InstanceAdd, KindFilter, LoaderChoice, LoaderKindArg},
    command::backup,
    command::clean,
    command::config_file,
    command::content,
    command::game_file,
    command::install::{StatusOutput, require_version, spawn_summary},
    command::instance,
    command::launch_flags::LaunchFlags,
    command::launch_info::LaunchInfo,
    command::loader_tag::{fabric_tag, forge_tags, neoforge_tag, quilt_tag},
    command::login,
    command::modpack,
    command::options,
    command::registry::find,
    command::server,
    command::theme,
    command::version_row::VersionRow,
    command::world,
    console::commands::InstanceFiles,
    console::prompt::ConsolePrompt,
    context::Context,
    stop_request::{self, INTERRUPTED, StopRequest, StopRequests},
    theme::{Style, Theme},
    ui::format,
    ui::game_log::GameLogFormatter,
    ui::render::{render_redacted, render_styled},
};

#[cfg(unix)]
const SIGNAL_EXIT_BASE: i32 = 128;
const EXIT_PATIENCE: Duration = Duration::from_secs(30);

/// Returns the game's exit code for launch/run (`INTERRUPTED` after Ctrl-C), else 0.
pub async fn execute(context: &Context, action: Action) -> Result<i32> {
    match action {
        Action::Versions(kind) => list_versions(context, kind).await.map(|()| 0),
        Action::Loaders { kind, version } => list_loaders(context, kind, version).await.map(|()| 0),
        Action::Instance(action) => instance::execute(context, action).await.map(|()| 0),
        Action::Backup(action) => backup::execute(context, action).await.map(|()| 0),
        Action::Content(place, action) => {
            content::execute(context, &place, action).await.map(|()| 0)
        }
        Action::World(action) => world::execute(context, action).await.map(|()| 0),
        Action::Server(action) => server::execute(context, action).map(|()| 0),
        Action::Options(action) => options::execute(context, action).map(|()| 0),
        Action::ConfigFile(action) => config_file::execute(context, action).await.map(|()| 0),
        Action::GameFile(kind, action) => game_file::execute(context, kind, action).map(|()| 0),
        Action::Clean => clean::execute(context).map(|()| 0),
        Action::Modpack(action) => modpack::execute(context, action).await.map(|()| 0),
        Action::Account(action) => account::execute(context, action).await.map(|()| 0),
        Action::Login(action) => login::execute(context, action).map(|()| 0),
        Action::Theme(action) => theme::execute(context, action).map(|()| 0),
        Action::Launch { instance, flags } => launch(context, &instance, &flags).await,
        Action::Run { version, flags } => run(context, version, &flags).await,
        Action::Help(page) => {
            let theme = context.theme().current();
            println!(
                "{}",
                format::help(&page, &theme, io::stdout().is_terminal())
            );
            Ok(0)
        }
        Action::Clear | Action::Exit => Ok(0),
    }
}

async fn list_versions(context: &Context, filter: KindFilter) -> Result<()> {
    let manifest = versions::fetch_manifest(context.client()?, context.paths()).await?;
    let theme = context.theme().current();
    let colored = io::stdout().is_terminal();
    let mut out = BufWriter::new(io::stdout().lock());
    manifest
        .versions
        .iter()
        .filter(|entry| filter.allows(entry.kind))
        .try_for_each(|entry| writeln!(out, "{}", VersionRow(entry).styled(&theme, colored)))?;
    Ok(out.flush()?)
}

async fn list_loaders(
    context: &Context,
    kind: LoaderKindArg,
    version: Option<String>,
) -> Result<()> {
    let mc_version = require_version(context, version).await?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let mut out = BufWriter::new(io::stdout().lock());
    match kind {
        LoaderKindArg::Fabric => {
            let versions =
                fabric::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, fabric_tag(&entry), &style)?;
            }
        }
        LoaderKindArg::Forge => {
            let versions =
                forge::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, forge_tags(&entry), &style)?;
            }
        }
        LoaderKindArg::Quilt => {
            let versions =
                quilt::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, quilt_tag(&entry), &style)?;
            }
        }
        LoaderKindArg::NeoForge => {
            let versions =
                neoforge::fetch_versions(context.client()?, &context.paths().loader(), &mc_version)
                    .await?;
            for entry in versions {
                write_tagged(&mut out, &entry.version, neoforge_tag(&entry), &style)?;
            }
        }
    }

    Ok(out.flush()?)
}

fn write_tagged(
    out: &mut impl Write,
    version: &str,
    tags: Option<impl Display>,
    style: &Style<'_>,
) -> io::Result<()> {
    match tags {
        Some(tags) => writeln!(
            out,
            "{}  {}",
            style.accent(version),
            style.service(&tags.to_string())
        ),
        None => writeln!(out, "{}", style.accent(version)),
    }
}

async fn run(context: &Context, version: Option<String>, flags: &LaunchFlags) -> Result<i32> {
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
            };
            let status = if flags.reserves_stdout() {
                StatusOutput::Stderr
            } else {
                StatusOutput::Stdout
            };
            instance::add(context, &mut instances, arguments, status).await?;
        }
    }

    launch(context, &version, flags).await
}

async fn launch(context: &Context, name: &str, flags: &LaunchFlags) -> Result<i32> {
    let preparation = StopWatch::new();
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, name)?;
    let mut effective = instance.clone();
    if effective.max_memory_mib.is_none() {
        effective.max_memory_mib = context.config().default_memory_mib;
    }

    let session = match &flags.player {
        Some(player) => Account::offline(player)?.session(),
        None => login::session(context, flags.dry_run, flags.offline).await?,
    };
    let running = (!flags.dry_run)
        .then(|| hold_while_running(context.paths(), instance))
        .transpose()?;
    let theme = context.theme().current();

    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let prepared = Launcher::new(context.client()?, context.paths(), &events)
        .with_offline(flags.offline)
        .prepare(&effective, &session, &flags.options)
        .await;
    drop(events);
    let command = prepared?;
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

    let Some(running) = running else {
        println!(
            "{}",
            render_styled(&command, &theme, io::stdout().is_terminal())
        );
        return Ok(0);
    };

    if tracing::enabled!(tracing::Level::TRACE) {
        let secret = (session.user_type == "msa").then_some(session.access_token.as_str());
        tracing::trace!(command = %render_redacted(&command, secret), "launch command");
    }

    let style = Style::stderr(&theme);
    if session.user_type == "legacy" {
        eprintln!(
            "{} {}",
            style.warning("playing offline as"),
            style.accent(&session.name),
        );
    }

    eprintln!(
        "{} {} {}",
        style.info("launched"),
        style.accent(name),
        style.muted(&format!("in {:.1} s", preparation.elapsed().as_secs_f64())),
    );
    tracing::debug!(
        elapsed = ?truncate_to_millis(preparation.elapsed()),
        account = %session.name,
        user_type = %session.user_type,
        arguments = command.arguments.len(),
        "starting {} in {}",
        command.executable.display(),
        command.working_directory.display(),
    );
    let playtime = StopWatch::new();
    let code = run_game(command, running, instance, flags, context).await?;
    let elapsed = truncate_to_millis(playtime.elapsed());
    match code {
        0 => tracing::debug!(?elapsed, "game exited with code 0"),
        INTERRUPTED => tracing::debug!(?elapsed, "game interrupted"),
        _ => tracing::warn!(?elapsed, "game exited with code {code}"),
    }

    Ok(code)
}

async fn run_game(
    #[cfg_attr(not(unix), expect(unused_mut))] mut command: LaunchCommand,
    running: FileLock,
    instance: &Instance,
    flags: &LaunchFlags,
    context: &Context,
) -> Result<i32> {
    let theme = context.theme().current();
    let reserves_stdout = flags.reserves_stdout();
    let color_stderr = io::stderr().is_terminal();
    let color_stdout = if reserves_stdout {
        color_stderr
    } else {
        io::stdout().is_terminal()
    };
    let output = if color_stdout || color_stderr {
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

    let mut game = GameProcess::spawn(&command, running, output)
        .with_context(|| format!("cannot start {}", command.executable.display()))?;
    if flags.json {
        let pid = game.id().expect("a game that was not waited for");
        let info = LaunchInfo::new(instance, pid, &command.working_directory);
        writeln!(io::stdout(), "{}", serde_json::to_string(&info)?)?;
    }

    #[cfg_attr(not(unix), expect(unused_variables))]
    let (mut prompt, commands) = if shows_prompt(flags) {
        let files = InstanceFiles::new(context.paths(), instance);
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
        ));
    }

    if let Some(stderr) = game.take_stderr() {
        forwarding.spawn(forward_stream(
            stderr,
            log_to(|| Box::new(io::stderr())),
            theme.clone(),
            color_stderr,
            true,
        ));
    }

    let finished = async {
        let status = game.wait().await?;
        running_game.take();
        finish_forwarding(&mut forwarding).await?;
        Ok(exit_code(status))
    };
    let request = tokio::select! {
        biased;
        request = next_request(&mut requests, &mut prompt) => request,
        code = finished => return code,
    };

    let notice = match request {
        StopRequest::Interrupt => "stopping the game, press Ctrl-C again to kill it",
        StopRequest::Terminate => "stopping the game",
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
    match request {
        StopRequest::Interrupt => Ok(INTERRUPTED),
        StopRequest::Terminate => stop_request::exit_terminated(),
    }
}

fn shows_prompt(flags: &LaunchFlags) -> bool {
    flags.has_console() && !flags.json && io::stdin().is_terminal() && io::stdout().is_terminal()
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
    }
}
