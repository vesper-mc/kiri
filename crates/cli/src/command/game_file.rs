use std::{
    fs,
    io::{self, Write},
    path::PathBuf,
    time::UNIX_EPOCH,
};

use anyhow::{Context as _, Result, bail};
use kiri_command::{Command, Suggestion};
use kiri_core::{
    client,
    game_file::{self, GameFile, GameFileKind},
    instance::Instance,
    paths::Paths,
    registry::instance::InstanceRegistry,
    time::{iso8601_utc, utc_timestamp},
};
use serde::Serialize;

use crate::{
    command::{
        Ctx, FilePath, Node, Words,
        action::{Action, GameFileAction},
        client as client_command, instance_argument, open, print_listing,
        registry::find,
        string,
    },
    context::Context,
    theme::Style,
    ui::{
        format,
        json::{self, path_string},
    },
};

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

pub(crate) fn log_command() -> Node {
    command(
        "log",
        GameFileKind::Log,
        "Read the game logs of an instance",
    )
    .alias("logs")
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
