use std::{
    borrow::Cow,
    io::{self, IsTerminal, Write},
    mem::DropGuard,
    path::{Path, PathBuf},
};

use anyhow::Result;
use kiri_command::{Command, Many, Word};
use kiri_core::{
    Error as CoreError,
    game_lock::require_stopped,
    instance::Instance,
    registry::instance::{InstanceRegistry, validate_name},
    time::StopWatch,
};
use kiri_meta::{
    loader::{Loader, LoaderKind},
    modrinth::select_version,
    side::Side,
};
use kiri_mods::{
    Error as ModError,
    client::ModrinthClient,
    modpack::{self, ExportOptions},
    store::Store,
};
use kiri_net::download::{Download, download_file};
use kiri_registry::PersistedRegistry;
use serde::Serialize;
use tokio::sync::mpsc::unbounded_channel;

use crate::{
    command::{
        FilePath, Node,
        action::{Action, LoaderChoice, ModpackAction},
        content::{AdoptedContent, SearchHitJson, adopt_unmanaged},
        install::{install, install_loader, spawn_summary},
        instance::InstanceJson,
        instance_names,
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
#[serde(rename_all = "camelCase")]
struct ModpackImportJson {
    instance: InstanceJson,
    downloaded_files: usize,
    override_files: usize,
    adopted: Vec<AdoptedContent>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ModpackExportJson<'a> {
    instance: &'a str,
    path: String,
    remote_files: usize,
    override_files: usize,
}

const SEARCH_LIMIT: u32 = 20;
const DESCRIPTION_MAX_CHARS: usize = 60;
const EXPORT_VERSION_ID: &str = "1.0.0";

pub async fn execute(context: &Context, action: ModpackAction) -> Result<()> {
    match action {
        ModpackAction::Import { file, name } => import_archive(context, &file, name).await,
        ModpackAction::Export { instance, output } => {
            export_instance(context, &instance, output).await
        }
        ModpackAction::Search { query } => search(context, &query).await,
        ModpackAction::Install { project, name } => install_remote(context, &project, name).await,
    }
}

async fn import_archive(
    context: &Context,
    file: &Path,
    requested_name: Option<String>,
) -> Result<()> {
    let stopwatch = StopWatch::new();
    let archive_path = file.to_path_buf();
    let info = tokio::task::spawn_blocking(move || modpack::inspect(&archive_path)).await??;
    let instance_name = requested_name.unwrap_or_else(|| info.index.name.trim().to_owned());
    validate_name(&instance_name)?;
    let mut registry = InstanceRegistry::load(context.paths())?;
    if registry.entries().get(&instance_name).is_some() {
        return Err(CoreError::AlreadyExists {
            what: "instance",
            name: instance_name,
        }
        .into());
    }

    let status = context.status_output();
    let vanilla = install(context, &info.mc_version, Side::Client, status).await?;
    let loader_choice = loader_choice(info.loader.as_ref());
    let loader = install_loader(
        context,
        &info.mc_version,
        Side::Client,
        &loader_choice,
        Some(&vanilla),
        None,
        status,
    )
    .await?;
    let instance = Instance {
        loader,
        ..Instance::new(&instance_name, info.mc_version)
    };
    let id = instance.id.clone();
    let game_dir = context.paths().instance_game_dir(&id);
    registry.add(instance.clone())?;

    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let result = modpack::import(
        context.client()?,
        file,
        &game_dir,
        &Store::new(context.paths().store()),
        &events,
    )
    .await;
    drop(events);
    let outcome = match result {
        Ok(outcome) => outcome,
        Err(error) => {
            let _ = registry.remove(&instance_name);
            let _ = summary.await;
            return Err(error.into());
        }
    };
    let _ = summary.await?;

    if !context.is_json() {
        let style = Style::stdout(&theme);
        println!(
            "{} {} ({} files, {} overrides) in {:.1} s",
            style.info("imported modpack"),
            style.accent(&instance_name),
            outcome.downloaded_files,
            outcome.override_files,
            stopwatch.elapsed().as_secs_f64(),
        );
    }

    let adopted = adopt_unmanaged(context, &id, instance.side).await?;
    if context.is_json() {
        return json::print(&ModpackImportJson {
            instance: InstanceJson::from_instance(&instance, context.paths()),
            downloaded_files: outcome.downloaded_files,
            override_files: outcome.override_files,
            adopted,
        });
    }

    Ok(())
}

async fn export_instance(
    context: &Context,
    instance_name: &str,
    output: Option<PathBuf>,
) -> Result<()> {
    let registry = InstanceRegistry::load(context.paths())?;
    let instance = find(&registry, instance_name)?.clone();
    let _stopped = require_stopped(context.paths(), &instance)?;
    let output = output.unwrap_or_else(|| {
        PathBuf::from(format!("{}.mrpack", kiri_fs::to_file_name(&instance.name)))
    });
    let game_dir = context.paths().instance_game_dir(&instance.id);
    let manifest_path = context.paths().instance_mods_json(&instance.id);
    let output_path = output.clone();
    let name = instance.name.clone();
    let outcome = tokio::task::spawn_blocking(move || {
        modpack::export(&ExportOptions {
            name: &name,
            version_id: EXPORT_VERSION_ID,
            summary: None,
            game_version: &instance.version,
            loader: instance.loader.as_ref(),
            game_dir: &game_dir,
            manifest_path: &manifest_path,
            output: &output_path,
        })
    })
    .await??;

    if context.is_json() {
        return json::print(&ModpackExportJson {
            instance: &instance.name,
            path: path_string(&output),
            remote_files: outcome.remote_files,
            override_files: outcome.override_files,
        });
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {} to {} ({} remote files, {} overrides)",
        style.info("exported"),
        style.accent(instance_name),
        style.accent(&output.display().to_string()),
        outcome.remote_files,
        outcome.override_files,
    );
    Ok(())
}

async fn search(context: &Context, query: &str) -> Result<()> {
    let client = ModrinthClient::new(context.client()?);
    let response = client.search_modpacks(query, SEARCH_LIMIT).await?;
    if context.is_json() {
        let hits: Vec<SearchHitJson> = response.hits.into_iter().map(SearchHitJson::from).collect();
        return json::print(&hits);
    }

    let theme = context.theme().current();
    if response.hits.is_empty() {
        let style = Style::stdout(&theme);
        println!("{}", style.muted("no modpacks found"));
        return Ok(());
    }

    let rows: Vec<Vec<String>> = response
        .hits
        .into_iter()
        .map(|hit| {
            vec![
                hit.slug,
                hit.title,
                hit.downloads.to_string(),
                truncate(&hit.description, DESCRIPTION_MAX_CHARS),
            ]
        })
        .collect();
    let rendered = format::table(&rows, &theme, io::stdout().is_terminal());
    let mut out = io::stdout().lock();
    out.write_all(rendered.as_bytes())?;
    Ok(out.flush()?)
}

async fn install_remote(context: &Context, slug_or_id: &str, name: Option<String>) -> Result<()> {
    let http = context.client()?;
    let client = ModrinthClient::new(http);
    let project = client.project(slug_or_id).await?;
    if project.project_type != "modpack" {
        return Err(ModError::NotAModpack {
            slug: project.slug,
            kind: project.project_type,
        }
        .into());
    }

    let versions = client.all_project_versions(&project.id).await?;
    let version = select_version(&versions, None).ok_or_else(|| ModError::NoModpackVersion {
        slug: project.slug.clone(),
    })?;
    let file = version
        .primary_file()
        .ok_or_else(|| ModError::NoVersionFile {
            slug: project.slug.clone(),
            version: version.version_number.clone(),
        })?;

    let temp_base = context.paths().cache().join("modpack.mrpack");
    let temp_path = kiri_fs::temp_path(&temp_base, "mrpack");
    let guard = DropGuard::new(temp_path, |path| {
        let _ = std::fs::remove_file(path);
    });

    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let download = Download {
        url: Cow::Borrowed(&file.url),
        path: (*guard).clone(),
        sha1: Some(&file.hashes.sha1),
        size: Some(file.size),
    };
    let downloaded = download_file(http, &download, &events).await;
    drop(events);
    downloaded?;
    let _ = summary.await?;

    import_archive(context, &guard, name).await
}

fn loader_choice(loader: Option<&Loader>) -> LoaderChoice {
    match loader {
        None => LoaderChoice::Vanilla,
        Some(loader) => match loader.kind {
            LoaderKind::Fabric => LoaderChoice::Fabric(Some(loader.version.clone())),
            LoaderKind::Forge => LoaderChoice::Forge(Some(loader.version.clone())),
            LoaderKind::Quilt => LoaderChoice::Quilt(Some(loader.version.clone())),
            LoaderKind::NeoForge => LoaderChoice::NeoForge(Some(loader.version.clone())),
            LoaderKind::Paper => LoaderChoice::Paper(Some(loader.version.clone())),
        },
    }
}

fn truncate(text: &str, max_chars: usize) -> String {
    let single_line = text.replace(['\r', '\n'], " ");
    let mut chars = single_line.chars();
    let prefix: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{}...", prefix.trim_end())
    } else {
        prefix
    }
}

pub(crate) fn command() -> Node {
    Command::literal("modpack")
        .alias("pack")
        .alias("mp")
        .help("Import, export, search, and install .mrpack modpacks")
        .then(
            Command::literal("import")
                .alias("imp")
                .help("Import a local .mrpack archive into a new instance")
                .then(
                    Command::arg("file", FilePath)
                        .help("Path to the .mrpack file")
                        .executes(|ctx| {
                            Ok(Action::Modpack(ModpackAction::Import {
                                file: PathBuf::from(string(ctx, "file")),
                                name: None,
                            }))
                        })
                        .then(
                            Command::arg("name", Word::new())
                                .help("Optional instance name")
                                .executes(|ctx| {
                                    Ok(Action::Modpack(ModpackAction::Import {
                                        file: PathBuf::from(string(ctx, "file")),
                                        name: Some(string(ctx, "name")),
                                    }))
                                }),
                        ),
                ),
        )
        .then(
            Command::literal("export")
                .alias("exp")
                .help("Export an instance as a .mrpack archive")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .executes(|ctx| {
                            Ok(Action::Modpack(ModpackAction::Export {
                                instance: string(ctx, "instance"),
                                output: None,
                            }))
                        })
                        .then(
                            Command::arg("output", FilePath)
                                .help("Optional output .mrpack path")
                                .executes(|ctx| {
                                    Ok(Action::Modpack(ModpackAction::Export {
                                        instance: string(ctx, "instance"),
                                        output: Some(PathBuf::from(string(ctx, "output"))),
                                    }))
                                }),
                        ),
                ),
        )
        .then(
            Command::literal("search")
                .alias("s")
                .alias("find")
                .help("Search modpacks on Modrinth")
                .then(
                    Command::arg("query", Many::new(Word::new()))
                        .help("Search query")
                        .executes(|ctx| {
                            let query = ctx.get::<Vec<String>>("query").join(" ");
                            Ok(Action::Modpack(ModpackAction::Search { query }))
                        }),
                ),
        )
        .then(
            Command::literal("install")
                .alias("i")
                .alias("add")
                .help("Install a modpack from Modrinth into a new instance")
                .then(
                    Command::arg("modpack", Word::new())
                        .help("Modrinth modpack slug or id")
                        .executes(|ctx| {
                            Ok(Action::Modpack(ModpackAction::Install {
                                project: string(ctx, "modpack"),
                                name: None,
                            }))
                        })
                        .then(
                            Command::arg("name", Word::new())
                                .help("Optional instance name")
                                .executes(|ctx| {
                                    Ok(Action::Modpack(ModpackAction::Install {
                                        project: string(ctx, "modpack"),
                                        name: Some(string(ctx, "name")),
                                    }))
                                }),
                        ),
                ),
        )
}
