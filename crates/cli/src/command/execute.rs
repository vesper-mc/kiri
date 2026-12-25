use std::{
    fmt::Display,
    io::{self, BufWriter, IsTerminal, Write},
    process::{ExitStatus, Stdio},
};

use anyhow::{Context as _, Result, bail};
use kiri_core::{
    game_lock::hold_while_running,
    install::versions,
    launch::LaunchOptions,
    launcher::Launcher,
    registry::instance::InstanceRegistry,
    time::{StopWatch, truncate_to_millis},
};
use kiri_loader::{fabric, forge, neoforge, quilt};
use kiri_registry::PersistedRegistry;
use tokio::{
    io::{AsyncBufReadExt, AsyncRead, BufReader},
    sync::mpsc::unbounded_channel,
};

use crate::{
    command::account,
    command::action::{Action, InstanceAdd, KindFilter, LoaderChoice, LoaderKindArg},
    command::backup,
    command::clean,
    command::config_file,
    command::content,
    command::game_file,
    command::install::{require_version, spawn_summary},
    command::instance,
    command::loader_tag::{fabric_tag, forge_tags, neoforge_tag, quilt_tag},
    command::login,
    command::modpack,
    command::options,
    command::registry::find,
    command::server,
    command::theme,
    command::version_row::VersionRow,
    command::world,
    context::Context,
    theme::{Style, Theme},
    ui::format,
    ui::game_log::GameLogFormatter,
    ui::render::{render_redacted, render_styled},
};

/// Returns the game's exit code for launch/run, else 0.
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
        Action::Launch {
            instance,
            dry_run,
            offline,
            options,
        } => launch(context, &instance, dry_run, offline, &options).await,
        Action::Run {
            version,
            dry_run,
            offline,
            options,
        } => run(context, version, dry_run, offline, &options).await,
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

async fn run(
    context: &Context,
    version: Option<String>,
    dry_run: bool,
    offline: bool,
    options: &LaunchOptions,
) -> Result<i32> {
    let version = require_version(context, version).await?;
    let mut instances = InstanceRegistry::load(context.paths())?;
    match instances.entries().get(&version) {
        Some(existing) if existing.version == version => {}
        Some(existing) => bail!(
            "instance {version} already exists with version {}; use `launch {version}`",
            existing.version
        ),
        None if offline => {
            bail!("instance {version} is not installed; run without --offline to download it")
        }
        None => {
            let arguments = InstanceAdd {
                name: version.clone(),
                version: Some(version.clone()),
                loader: LoaderChoice::Vanilla,
            };
            instance::add(context, &mut instances, arguments).await?;
        }
    }

    launch(context, &version, dry_run, offline, options).await
}

async fn launch(
    context: &Context,
    name: &str,
    dry_run: bool,
    offline: bool,
    options: &LaunchOptions,
) -> Result<i32> {
    let preparation = StopWatch::new();
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, name)?;
    let mut effective = instance.clone();
    if effective.max_memory_mib.is_none() {
        effective.max_memory_mib = context.config().default_memory_mib;
    }

    let session = login::session(context, dry_run, offline).await?;
    let _running = (!dry_run)
        .then(|| hold_while_running(context.paths(), instance))
        .transpose()?;
    let theme = context.theme().current();

    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let prepared = Launcher::new(context.client()?, context.paths(), &events)
        .with_offline(offline)
        .prepare(&effective, &session, options)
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

    if dry_run {
        println!(
            "{}",
            render_styled(&command, &theme, io::stdout().is_terminal())
        );
        return Ok(0);
    }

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
    let status = run_game(&command, &theme)
        .await
        .with_context(|| format!("cannot start {}", command.executable.display()))?;
    let code = status.code().unwrap_or(1);
    if code == 0 {
        tracing::debug!(elapsed = ?truncate_to_millis(playtime.elapsed()), "game exited with code 0");
    } else {
        tracing::warn!(elapsed = ?truncate_to_millis(playtime.elapsed()), "game exited with code {code}");
    }

    Ok(code)
}

async fn run_game(
    command: &kiri_core::launch::LaunchCommand,
    theme: &Theme,
) -> io::Result<ExitStatus> {
    let color_stdout = io::stdout().is_terminal();
    let color_stderr = io::stderr().is_terminal();
    let mut process = tokio::process::Command::new(&command.executable);
    process
        .args(&command.arguments)
        .envs(&command.env)
        .current_dir(&command.working_directory)
        .kill_on_drop(true);
    if !color_stdout && !color_stderr {
        return process.status().await;
    }

    let mut child = process
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let stdout = child.stdout.take().expect("piped stdout");
    let stderr = child.stderr.take().expect("piped stderr");

    let forward_out = forward_stream(stdout, io::stdout(), theme, color_stdout, false);
    let forward_err = forward_stream(stderr, io::stderr(), theme, color_stderr, true);
    let ((), (), status) = tokio::try_join!(forward_out, forward_err, child.wait())?;
    Ok(status)
}

async fn forward_stream<R: AsyncRead + Unpin, W: Write>(
    stream: R,
    mut sink: W,
    theme: &Theme,
    colored: bool,
    is_stderr: bool,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    let mut formatter = GameLogFormatter::new(theme, colored, is_stderr);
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
