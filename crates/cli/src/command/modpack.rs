use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
};

use anyhow::Result;
use kiri_app::modpack::ImportedModpack;
use kiri_command::{Command, Many, Word};
use kiri_core::{
    game_lock::require_stopped, registry::instance::InstanceRegistry, time::StopWatch,
};
use kiri_mods::{
    client::ModrinthClient,
    modpack::{self, ExportOptions},
};
use serde::Serialize;

use crate::{
    app,
    command::{
        FilePath, Node,
        action::{Action, ModpackAction},
        content::{AdoptedContentJson, SearchHitJson, adopt_unmanaged},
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
    adopted: Vec<AdoptedContentJson>,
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
    let mut registry = InstanceRegistry::load(context.paths())?;
    let ImportedModpack { instance, outcome } =
        app::run(context, context.status_output(), async |app| {
            app.import_modpack(&mut registry, file, requested_name)
                .await
        })
        .await?;
    if !context.is_json() {
        let theme = context.theme().current();
        let style = Style::stdout(&theme);
        println!(
            "{} {} ({} files, {} overrides) in {:.1} s",
            style.info("imported modpack"),
            style.accent(&instance.name),
            outcome.downloaded_files,
            outcome.override_files,
            stopwatch.elapsed().as_secs_f64(),
        );
    }

    let adopted = adopt_unmanaged(context, &instance.id, instance.side).await?;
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
    let downloaded = app::run(context, context.status_output(), async |app| {
        app.download_modpack(slug_or_id).await
    })
    .await?;
    import_archive(context, downloaded.path(), name).await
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
