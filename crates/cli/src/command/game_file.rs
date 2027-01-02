use std::{
    fs::{self, File},
    io::{self, IsTerminal, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    time::{Duration, UNIX_EPOCH},
};

use anyhow::{Context as _, Result, bail};
use kiri_command::{Argument, Command, Reader, Suggestion};
use kiri_core::{
    client,
    game_file::{self, GameFile, GameFileKind},
    instance::Instance,
    paths::Paths,
    registry::instance::InstanceRegistry,
    running::{self, RunningInstance},
    time::{iso8601_utc, utc_timestamp},
};
use serde::Serialize;

use crate::{
    command::{
        Ctx, FilePath, Node, Words,
        action::{Action, GameFileAction, LogTailAction},
        candidates::Candidates,
        client as client_command, instance_argument, open, print_listing,
        registry::find,
        string,
    },
    context::Context,
    theme::Style,
    ui::{
        format,
        game_log::GameLogFormatter,
        json::{self, path_string},
    },
};

const FOLLOW_POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct LogTailFlags {
    follow: bool,
    lines: Option<usize>,
    client: Option<String>,
}

struct LogTailFlagsArg {
    allow_follow: bool,
}

#[derive(Serialize)]
struct LogTailJson<'a> {
    instance: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pid: Option<u32>,
    path: String,
    running: bool,
    content: String,
}

#[derive(Serialize)]
struct LogLineJson<'a> {
    line: &'a str,
}

#[derive(Serialize)]
struct GameFileJson {
    name: String,
    path: String,
    size: u64,
    modified: String,
}

impl GameFileJson {
    fn from_file(file: &GameFile) -> Self {
        Self {
            name: file.name.clone(),
            path: path_string(&file.path),
            size: file.size,
            modified: modified_iso(file),
        }
    }
}

#[derive(Serialize)]
struct GameFileViewJson {
    name: String,
    path: String,
    size: u64,
    modified: String,
    content: String,
}

#[derive(Serialize)]
struct GameFileExportJson<'a> {
    instance: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    client: Option<&'a str>,
    file: String,
    path: String,
}

pub fn execute(context: &Context, kind: GameFileKind, action: GameFileAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    let is_json = context.is_json();
    match action {
        GameFileAction::List { instance, client } => {
            let stored = find(&instances, &instance)?;
            let dir = game_directory(context.paths(), stored, client.as_deref())?;
            let files = game_file::list(&dir, kind)?;
            if is_json {
                let items: Vec<GameFileJson> = files.iter().map(GameFileJson::from_file).collect();
                return json::print(&items);
            }

            let rows: Vec<Vec<String>> = files
                .into_iter()
                .map(|file| {
                    let written = written_at(&file);
                    vec![file.name, written, format::file_size(file.size)]
                })
                .collect();
            print_listing(&rows, &format!("no {}s", kind.name()), &theme)?;
        }
        GameFileAction::View {
            instance,
            file,
            client,
        } => {
            let stored = find(&instances, &instance)?;
            let dir = game_directory(context.paths(), stored, client.as_deref())?;
            let found = game_file::find(&dir, kind, file.as_deref())?;
            if kind == GameFileKind::Screenshot {
                open::open(&found.path)?;
                if is_json {
                    return json::print(&GameFileJson::from_file(&found));
                }
            } else {
                let content = game_file::read_text(&found)?;
                if is_json {
                    let modified = modified_iso(&found);
                    return json::print(&GameFileViewJson {
                        name: found.name,
                        path: path_string(&found.path),
                        size: found.size,
                        modified,
                        content,
                    });
                }

                let mut out = io::stdout().lock();
                out.write_all(content.as_bytes())?;
                out.flush()?;
            }
        }
        GameFileAction::Export {
            instance,
            file,
            output,
            client,
        } => {
            let stored = find(&instances, &instance)?;
            let dir = game_directory(context.paths(), stored, client.as_deref())?;
            let found = game_file::find(&dir, kind, Some(&file))?;
            let output = match output {
                Some(directory) if directory.is_dir() => directory.join(&found.name),
                Some(output) => output,
                None => PathBuf::from(&found.name),
            };
            if output.exists() {
                bail!("{} already exists", output.display());
            }

            fs::copy(&found.path, &output)
                .with_context(|| format!("cannot write {}", output.display()))?;
            if is_json {
                return json::print(&GameFileExportJson {
                    instance: &stored.name,
                    client: client.as_deref(),
                    file: found.name,
                    path: path_string(&output),
                });
            }

            let style = Style::stdout(&theme);
            println!(
                "{} {} {} {}",
                style.info(&format!("exported {}", kind.name())),
                style.accent(&found.name),
                style.muted("to"),
                style.accent(&output.display().to_string()),
            );
        }
    }

    Ok(())
}

fn game_directory(
    paths: &Paths,
    instance: &Instance,
    client: Option<&str>,
) -> kiri_core::Result<PathBuf> {
    match client {
        Some(client) => client::directory(paths, &instance.id, client),
        None => Ok(paths.instance_game_dir(&instance.id)),
    }
}

fn modified_seconds(file: &GameFile) -> u64 {
    file.modified
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

fn written_at(file: &GameFile) -> String {
    utc_timestamp(modified_seconds(file))
}

fn modified_iso(file: &GameFile) -> String {
    iso8601_utc(modified_seconds(file))
}

fn file_names(kind: GameFileKind) -> Words {
    Words::new()
        .suggests(move |ctx: Ctx| {
            let client = ctx.try_get::<String>("client").map(String::as_str);
            ctx.source
                .instance(ctx.get::<String>("instance"))
                .and_then(|instance| game_directory(&ctx.source.paths, instance, client).ok())
                .and_then(|dir| game_file::list(&dir, kind).ok())
                .unwrap_or_default()
                .into_iter()
                .map(|file| {
                    let written = written_at(&file);
                    Suggestion::described(file.name, written)
                })
                .collect()
        })
        .preserve_order()
}

pub async fn execute_log_tail(context: &Context, action: LogTailAction) -> Result<()> {
    let paths = context.paths();
    let instances = InstanceRegistry::load(paths)?;
    let stored = find(&instances, &action.instance)?;
    let (path, active_run) = resolve_log_source(paths, stored, action.client.as_deref())?;
    let theme = context.theme().current();
    let is_json = context.is_json();

    if !action.follow {
        let content = read_tail_source(&path, active_run.is_some())?;
        let tailed = tail_lines(&content, action.lines);
        if is_json {
            return json::print(&LogTailJson {
                instance: &stored.name,
                client: action.client.as_deref(),
                pid: active_run.as_ref().map(|run| run.pid),
                path: path_string(&path),
                running: active_run.is_some(),
                content: tailed.to_owned(),
            });
        }

        let colored = io::stdout().is_terminal();
        let mut formatter = GameLogFormatter::new(&theme, colored, false);
        let mut out = io::stdout().lock();
        for line in tailed.split_inclusive('\n') {
            out.write_all(formatter.format_line(line).as_bytes())?;
        }

        out.flush()?;
        return Ok(());
    }

    follow_log(
        paths,
        &path,
        active_run.as_ref(),
        action.lines,
        &theme,
        is_json,
    )
    .await
}

fn resolve_log_source(
    paths: &Paths,
    instance: &Instance,
    client: Option<&str>,
) -> Result<(PathBuf, Option<RunningInstance>)> {
    let all_runs = running::list(paths)?;
    if let Some(run) = all_runs
        .iter()
        .rfind(|run| run.instance_id == instance.id && run.client.as_deref() == client)
    {
        let path = run.output_log.clone().unwrap_or_else(|| {
            run.game_directory
                .join(GameFileKind::Log.directory())
                .join("latest.log")
        });
        return Ok((path, Some(run.clone())));
    }

    let last_bg = paths.last_run_log(&instance.id, client).ok().and_then(|p| {
        let metadata = fs::metadata(&p).ok()?;
        metadata.is_file().then(|| (p, metadata.modified().ok()))
    });
    let game_log = game_directory(paths, instance, client)
        .and_then(|dir| game_file::find(&dir, GameFileKind::Log, None))
        .ok()
        .map(|file| (file.path, Some(file.modified)));

    match (last_bg, game_log) {
        (Some((bg_path, bg_time)), Some((game_path, game_time))) => {
            if bg_time >= game_time {
                Ok((bg_path, None))
            } else {
                Ok((game_path, None))
            }
        }
        (Some((bg_path, _)), None) => Ok((bg_path, None)),
        (None, Some((game_path, _))) => Ok((game_path, None)),
        (None, None) => {
            if client.is_some() {
                game_directory(paths, instance, client)?;
            } else {
                let running_clients: Vec<String> = all_runs
                    .iter()
                    .filter(|run| run.instance_id == instance.id)
                    .filter_map(|run| run.client.clone())
                    .collect();
                if !running_clients.is_empty() {
                    bail!(
                        "no logs for {}; running clients: {} (pass --client <name>)",
                        instance.name,
                        running_clients.join(", ")
                    );
                }
            }

            Err(kiri_core::Error::NotFound {
                what: "log",
                name: "none written yet".to_owned(),
            }
            .into())
        }
    }
}

fn read_tail_source(path: &Path, is_running: bool) -> Result<String> {
    if !path.is_file() {
        if is_running {
            return Ok(String::new());
        }

        return Err(kiri_core::Error::NotFound {
            what: "log",
            name: "none written yet".to_owned(),
        }
        .into());
    }

    if path.extension().is_some_and(|extension| extension == "gz") {
        let file = GameFile {
            name: path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default(),
            path: path.to_path_buf(),
            size: 0,
            modified: UNIX_EPOCH,
        };
        return Ok(game_file::read_text(&file)?);
    }

    let bytes = fs::read(path).map_err(|source| kiri_core::Error::io(path, source))?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

async fn follow_log(
    paths: &Paths,
    path: &Path,
    active_run: Option<&RunningInstance>,
    lines: Option<usize>,
    theme: &crate::theme::Theme,
    is_json: bool,
) -> Result<()> {
    if !path.is_file() {
        let Some(run) = active_run else {
            return Ok(());
        };
        loop {
            if path.is_file() {
                break;
            }

            if !running::is_alive(paths, run)? {
                return Ok(());
            }

            tokio::time::sleep(FOLLOW_POLL_INTERVAL).await;
        }
    }

    let mut file = match File::open(path) {
        Ok(file) => file,
        Err(source) if source.kind() == io::ErrorKind::NotFound && active_run.is_some() => {
            return Ok(());
        }
        Err(source) => return Err(kiri_core::Error::io(path, source).into()),
    };

    let mut initial = Vec::new();
    file.read_to_end(&mut initial)
        .map_err(|source| kiri_core::Error::io(path, source))?;
    let mut pos = initial.len() as u64;

    let mut formatter = GameLogFormatter::new(theme, io::stdout().is_terminal(), false);
    let mut pending = Vec::new();
    if lines != Some(0) {
        let start = tail_offset(&initial, lines);
        pending.extend_from_slice(&initial[start..]);
        emit_complete_lines(&mut pending, &mut formatter, is_json)?;
    }

    if let Some(run) = active_run {
        let mut buffer = Vec::new();
        loop {
            let len = file
                .metadata()
                .map_err(|source| kiri_core::Error::io(path, source))?
                .len();
            if len < pos {
                file.seek(SeekFrom::Start(0))
                    .map_err(|source| kiri_core::Error::io(path, source))?;
                pos = 0;
                pending.clear();
            }

            buffer.clear();
            let read = file
                .read_to_end(&mut buffer)
                .map_err(|source| kiri_core::Error::io(path, source))?;
            if read > 0 {
                pos += read as u64;
                pending.extend_from_slice(&buffer);
                emit_complete_lines(&mut pending, &mut formatter, is_json)?;
            }

            if !running::is_alive(paths, run)? {
                buffer.clear();
                let read = file
                    .read_to_end(&mut buffer)
                    .map_err(|source| kiri_core::Error::io(path, source))?;
                if read > 0 {
                    pending.extend_from_slice(&buffer);
                    emit_complete_lines(&mut pending, &mut formatter, is_json)?;
                }

                if !pending.is_empty() {
                    emit_line(&pending, &mut formatter, is_json)?;
                    pending.clear();
                }

                break;
            }

            tokio::time::sleep(FOLLOW_POLL_INTERVAL).await;
        }
    } else if !pending.is_empty() {
        emit_line(&pending, &mut formatter, is_json)?;
    }

    Ok(())
}

fn emit_complete_lines(
    pending: &mut Vec<u8>,
    formatter: &mut GameLogFormatter<'_>,
    is_json: bool,
) -> Result<()> {
    let Some(last_newline) = pending.iter().rposition(|&byte| byte == b'\n') else {
        return Ok(());
    };

    let complete = pending.drain(..=last_newline).collect::<Vec<u8>>();
    let mut out = io::stdout().lock();
    for line in complete.split_inclusive(|&byte| byte == b'\n') {
        write_log_line(&mut out, line, formatter, is_json)?;
    }

    out.flush()?;
    Ok(())
}

fn emit_line(line: &[u8], formatter: &mut GameLogFormatter<'_>, is_json: bool) -> Result<()> {
    let mut out = io::stdout().lock();
    write_log_line(&mut out, line, formatter, is_json)?;
    out.flush()?;
    Ok(())
}

fn write_log_line(
    out: &mut impl Write,
    raw: &[u8],
    formatter: &mut GameLogFormatter<'_>,
    is_json: bool,
) -> Result<()> {
    let text = String::from_utf8_lossy(raw);
    if is_json {
        let stripped = text
            .strip_suffix("\r\n")
            .or_else(|| text.strip_suffix('\n'))
            .unwrap_or(&text);
        let encoded = serde_json::to_string(&LogLineJson { line: stripped })?;
        out.write_all(encoded.as_bytes())?;
        out.write_all(b"\n")?;
    } else {
        out.write_all(formatter.format_line(&text).as_bytes())?;
    }

    Ok(())
}

fn tail_lines(text: &str, lines: Option<usize>) -> &str {
    &text[tail_offset(text.as_bytes(), lines)..]
}

fn tail_offset(bytes: &[u8], lines: Option<usize>) -> usize {
    let Some(limit) = lines else {
        return 0;
    };
    if limit == 0 {
        return bytes.len();
    }

    let search = bytes.strip_suffix(b"\n").unwrap_or(bytes);
    let mut seen = 0;
    for (index, &byte) in search.iter().enumerate().rev() {
        if byte == b'\n' {
            seen += 1;
            if seen == limit {
                return index + 1;
            }
        }
    }

    0
}

pub(crate) fn log_command() -> Node {
    let tail_with = |ctx: Ctx, follow: bool| {
        let flags = ctx.get::<LogTailFlags>("flags");
        Action::LogTail(LogTailAction {
            instance: string(ctx, "instance"),
            client: flags.client.clone(),
            follow: follow || flags.follow,
            lines: flags.lines,
        })
    };
    command(
        "log",
        GameFileKind::Log,
        "Read the game logs of an instance",
    )
    .alias("logs")
    .then(
        Command::literal("follow")
            .alias("tail")
            .help("Stream the log of an instance as it runs")
            .then(
                instance_argument()
                    .executes(|ctx| {
                        Ok(Action::LogTail(LogTailAction {
                            instance: string(ctx, "instance"),
                            client: None,
                            follow: true,
                            lines: None,
                        }))
                    })
                    .then(
                        Command::arg(
                            "flags",
                            LogTailFlagsArg {
                                allow_follow: false,
                            },
                        )
                        .help("Log flags (--lines, --client)")
                        .executes(move |ctx| Ok(tail_with(ctx, true))),
                    ),
            ),
    )
    .then(
        instance_argument()
            .executes(|ctx| {
                Ok(Action::LogTail(LogTailAction {
                    instance: string(ctx, "instance"),
                    client: None,
                    follow: false,
                    lines: None,
                }))
            })
            .then(
                Command::arg("flags", LogTailFlagsArg { allow_follow: true })
                    .help("Log flags (--follow, --lines, --client)")
                    .executes(move |ctx| Ok(tail_with(ctx, false))),
            ),
    )
}

impl Argument<Candidates, Action> for LogTailFlagsArg {
    type Value = LogTailFlags;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<Self::Value, Self::Error> {
        let mut parsed = LogTailFlags::default();
        while {
            reader.skip_whitespace();
            !reader.is_at_end()
        } {
            let flag = reader.read_token().map_err(|error| error.to_string())?;
            match flag.as_str() {
                "--follow" | "-f" if self.allow_follow => {
                    if parsed.follow {
                        return Err("duplicate flag --follow".to_owned());
                    }

                    parsed.follow = true;
                }
                "--lines" | "-n" => {
                    if parsed.lines.is_some() {
                        return Err("duplicate flag --lines".to_owned());
                    }

                    reader.skip_whitespace();
                    if reader.is_at_end() {
                        return Err("expected a value for --lines".to_owned());
                    }

                    let raw = reader.read_token().map_err(|error| error.to_string())?;
                    let count = raw.parse::<usize>().map_err(|_| {
                        format!("invalid line count '{raw}': expected a non-negative integer")
                    })?;
                    parsed.lines = Some(count);
                }
                "--client" => {
                    if parsed.client.is_some() {
                        return Err("duplicate flag --client".to_owned());
                    }

                    reader.skip_whitespace();
                    if reader.is_at_end() {
                        return Err("expected a value for --client".to_owned());
                    }

                    let value = reader.read_token().map_err(|error| error.to_string())?;
                    if value.trim().is_empty() {
                        return Err("--client cannot be empty".to_owned());
                    }

                    parsed.client = Some(value);
                }
                other => return Err(format!("unknown log flag: {other}")),
            }
        }

        Ok(parsed)
    }

    fn suggest(&self, typed: &str, ctx: Ctx, out: &mut Vec<Suggestion>) {
        if self.allow_follow
            && ctx.try_get::<String>("instance").is_some_and(|name| {
                ["list", "ls", "view", "show", "export", "follow", "tail"]
                    .iter()
                    .any(|subcommand| name.eq_ignore_ascii_case(subcommand))
            })
        {
            return;
        }

        let Some(state) = scan_log_tail_flags(typed, self.allow_follow) else {
            return;
        };
        match state.expecting {
            LogTailExpecting::Client => {
                if let Some(instance) = ctx
                    .try_get::<String>("instance")
                    .and_then(|name| ctx.source.instance(name))
                {
                    let stored = client::list(&ctx.source.paths, &instance.id).unwrap_or_default();
                    let active = running::list(&ctx.source.paths)
                        .unwrap_or_default()
                        .into_iter()
                        .filter(|run| run.instance_id == instance.id)
                        .filter_map(|run| run.client);
                    out.extend(stored.into_iter().chain(active).map(Suggestion::new));
                }
            }
            LogTailExpecting::Lines => {}
            LogTailExpecting::Flag => {
                if self.allow_follow && !state.follow {
                    out.push(Suggestion::described(
                        "--follow",
                        "Stream new lines as they are written",
                    ));
                }

                if !state.lines {
                    out.push(Suggestion::described(
                        "--lines",
                        "Show only the last N lines",
                    ));
                }

                if !state.client {
                    out.push(Suggestion::described(
                        "--client",
                        "Read logs of an isolated client",
                    ));
                }
            }
        }
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy)]
enum LogTailExpecting {
    Flag,
    Lines,
    Client,
}

struct LogTailScanState {
    expecting: LogTailExpecting,
    follow: bool,
    lines: bool,
    client: bool,
}

fn scan_log_tail_flags(typed: &str, allow_follow: bool) -> Option<LogTailScanState> {
    let trailing_space = typed.ends_with(|ch: char| ch.is_whitespace());
    let mut reader = Reader::at(typed, 0);
    let mut tokens = Vec::new();
    while {
        reader.skip_whitespace();
        !reader.is_at_end()
    } {
        let token = match reader.read_token() {
            Ok(token) => token,
            Err(_) => reader.read_rest().to_owned(),
        };
        tokens.push(token);
    }

    let complete = if trailing_space || tokens.is_empty() {
        tokens.as_slice()
    } else {
        &tokens[..tokens.len() - 1]
    };

    let mut state = LogTailScanState {
        expecting: LogTailExpecting::Flag,
        follow: false,
        lines: false,
        client: false,
    };
    let mut index = 0;
    while index < complete.len() {
        match complete[index].as_str() {
            "--follow" | "-f" if allow_follow => {
                state.follow = true;
                index += 1;
            }
            "--lines" | "-n" => {
                state.lines = true;
                if index + 1 >= complete.len() {
                    state.expecting = LogTailExpecting::Lines;
                    return Some(state);
                }

                index += 2;
            }
            "--client" => {
                state.client = true;
                if index + 1 >= complete.len() {
                    state.expecting = LogTailExpecting::Client;
                    return Some(state);
                }

                index += 2;
            }
            _ => return None,
        }
    }

    Some(state)
}

pub(crate) fn crash_command() -> Node {
    command(
        "crash",
        GameFileKind::CrashReport,
        "Read the crash reports of an instance",
    )
    .alias("crashes")
}

pub(crate) fn screenshot_command() -> Node {
    command(
        "screenshot",
        GameFileKind::Screenshot,
        "View and export the screenshots of an instance",
    )
    .alias("screenshots")
}

fn client_arg(attach: impl FnOnce(Node) -> Node) -> Node {
    Command::literal("--client")
        .help("Read files of an isolated client")
        .then(attach(
            Command::arg("client", client_command::client_names()).help("Client name"),
        ))
}

fn client_flag(executes: impl Fn(Ctx) -> Action + 'static) -> Node {
    client_arg(|node| node.executes(move |ctx| Ok(executes(ctx))))
}

fn command(name: &str, kind: GameFileKind, help: &str) -> Node {
    let listing = move |ctx: Ctx, client| {
        Action::GameFile(
            kind,
            GameFileAction::List {
                instance: string(ctx, "instance"),
                client,
            },
        )
    };
    let viewing = move |ctx: Ctx, file, client| {
        Action::GameFile(
            kind,
            GameFileAction::View {
                instance: string(ctx, "instance"),
                file,
                client,
            },
        )
    };
    let exporting = move |ctx: Ctx, output, client| {
        Action::GameFile(
            kind,
            GameFileAction::Export {
                instance: string(ctx, "instance"),
                file: string(ctx, "file"),
                output,
                client,
            },
        )
    };
    Command::literal(name)
        .help(help)
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List them, newest first")
                .then(
                    instance_argument()
                        .executes(move |ctx| Ok(listing(ctx, None)))
                        .then(client_flag(move |ctx| {
                            listing(ctx, Some(string(ctx, "client")))
                        })),
                ),
        )
        .then(
            Command::literal("view")
                .alias("show")
                .help("Show the newest, or the given one")
                .then(
                    instance_argument()
                        .executes(move |ctx| Ok(viewing(ctx, None, None)))
                        .then(
                            Command::arg("file", file_names(kind))
                                .help("File name")
                                .executes(move |ctx| {
                                    Ok(viewing(ctx, Some(string(ctx, "file")), None))
                                })
                                .then(client_flag(move |ctx| {
                                    viewing(
                                        ctx,
                                        Some(string(ctx, "file")),
                                        Some(string(ctx, "client")),
                                    )
                                })),
                        )
                        .then(client_arg(|node| {
                            node.executes(move |ctx| {
                                Ok(viewing(ctx, None, Some(string(ctx, "client"))))
                            })
                            .then(
                                Command::arg("file", file_names(kind))
                                    .help("File name")
                                    .executes(move |ctx| {
                                        Ok(viewing(
                                            ctx,
                                            Some(string(ctx, "file")),
                                            Some(string(ctx, "client")),
                                        ))
                                    }),
                            )
                        })),
                ),
        )
        .then(
            Command::literal("export")
                .help("Copy one out of the instance")
                .then(
                    instance_argument()
                        .then(
                            Command::arg("file", file_names(kind))
                                .help("File name")
                                .executes(move |ctx| Ok(exporting(ctx, None, None)))
                                .then(
                                    Command::arg("output", FilePath)
                                        .help("Optional file or directory to write to")
                                        .executes(move |ctx| {
                                            let output = PathBuf::from(string(ctx, "output"));
                                            Ok(exporting(ctx, Some(output), None))
                                        })
                                        .then(client_flag(move |ctx| {
                                            let output = PathBuf::from(string(ctx, "output"));
                                            exporting(
                                                ctx,
                                                Some(output),
                                                Some(string(ctx, "client")),
                                            )
                                        })),
                                )
                                .then(client_arg(|node| {
                                    node.executes(move |ctx| {
                                        Ok(exporting(ctx, None, Some(string(ctx, "client"))))
                                    })
                                    .then(
                                        Command::arg("output", FilePath)
                                            .help("Optional file or directory to write to")
                                            .executes(move |ctx| {
                                                let output = PathBuf::from(string(ctx, "output"));
                                                Ok(exporting(
                                                    ctx,
                                                    Some(output),
                                                    Some(string(ctx, "client")),
                                                ))
                                            }),
                                    )
                                })),
                        )
                        .then(client_arg(|node| {
                            node.then(
                                Command::arg("file", file_names(kind))
                                    .help("File name")
                                    .executes(move |ctx| {
                                        Ok(exporting(ctx, None, Some(string(ctx, "client"))))
                                    })
                                    .then(
                                        Command::arg("output", FilePath)
                                            .help("Optional file or directory to write to")
                                            .executes(move |ctx| {
                                                let output = PathBuf::from(string(ctx, "output"));
                                                Ok(exporting(
                                                    ctx,
                                                    Some(output),
                                                    Some(string(ctx, "client")),
                                                ))
                                            }),
                                    ),
                            )
                        })),
                ),
        )
}
