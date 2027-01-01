use std::{
    io::{self, IsTerminal, Write},
    path::PathBuf,
};

use anyhow::Result;
use kiri_command::{Command, Many, Suggestion, Word};
use kiri_core::{
    game_lock::require_stopped,
    instance::{Instance, InstanceId},
    paths::Paths,
    registry::instance::InstanceRegistry,
    world,
};
use kiri_fs::FileLock;
use kiri_meta::{loader::LoaderKind, modrinth::SearchHit, side::Side};
use kiri_mods::{
    Error as ModError,
    client::ModrinthClient,
    content::{ContentFiles, ContentKind},
    manager::{InstallOutcome, ModManager, list_mods},
    manifest::InstalledMod,
    store::Store,
};
use serde::Serialize;
use tokio::sync::mpsc::unbounded_channel;

use crate::{
    command::{
        Ctx, FilePath, Node, Words,
        action::{Action, ContentAction, ContentPlace},
        install::spawn_summary,
        instance_names,
        registry::find,
        string,
        world::world_names,
    },
    context::Context,
    theme::{Style, Theme},
    ui::{format, json},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AdoptedContent {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub world: Option<String>,
    pub count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchHitJson {
    pub project_id: String,
    pub slug: String,
    pub title: String,
    pub description: String,
    pub downloads: u64,
    pub categories: Vec<String>,
    pub versions: Vec<String>,
}

impl From<SearchHit> for SearchHitJson {
    fn from(hit: SearchHit) -> Self {
        Self {
            project_id: hit.project_id,
            slug: hit.slug,
            title: hit.title,
            description: hit.description,
            downloads: hit.downloads,
            categories: hit.categories,
            versions: hit.versions,
        }
    }
}

#[derive(Serialize)]
#[serde(untagged)]
enum ContentListItemJson {
    Managed(ManagedContentJson),
    Unmanaged(UnmanagedContentJson),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ManagedContentJson {
    managed: bool,
    slug: String,
    title: String,
    version: String,
    filename: String,
    sha1: String,
    size: u64,
    dependency: bool,
    enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version_id: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct UnmanagedContentJson {
    managed: bool,
    filename: String,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstalledContentJson<'a> {
    slug: &'a str,
    title: &'a str,
    version: &'a str,
    filename: &'a str,
    sha1: &'a str,
    size: u64,
    dependency: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    project_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    version_id: Option<&'a str>,
}

impl<'a> From<&'a InstalledMod> for InstalledContentJson<'a> {
    fn from(entry: &'a InstalledMod) -> Self {
        Self {
            slug: &entry.slug,
            title: &entry.title,
            version: entry.version(),
            filename: &entry.filename,
            sha1: &entry.sha1,
            size: entry.size,
            dependency: entry.dependency,
            project_id: entry
                .modrinth
                .as_ref()
                .map(|source| source.project_id.as_str()),
            version_id: entry
                .modrinth
                .as_ref()
                .map(|source| source.version_id.as_str()),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentUpdateItemJson<'a> {
    slug: &'a str,
    from_version: &'a str,
    to_version: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentSkippedJson<'a> {
    slug: &'a str,
    reason: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentUpdateJson<'a> {
    updated: Vec<ContentUpdateItemJson<'a>>,
    up_to_date: usize,
    skipped: Vec<ContentSkippedJson<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentToggleJson<'a> {
    name: &'a str,
    filename: &'a str,
    enabled: bool,
    changed: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentRemovedJson<'a> {
    name: &'a str,
    filename: &'a str,
    managed: bool,
}

const SEARCH_LIMIT: u32 = 20;
const DESCRIPTION_MAX_CHARS: usize = 60;

pub async fn execute(context: &Context, place: &ContentPlace, action: ContentAction) -> Result<()> {
    match action {
        ContentAction::Search { query } => search(context, place.kind, &query).await,
        ContentAction::List { instance } => list(context, place, &instance),
        ContentAction::Install {
            instance,
            project,
            version,
        } => install(context, place, &instance, &project, version.as_deref()).await,
        ContentAction::Add { instance, files } => add(context, place, &instance, &files).await,
        ContentAction::Update { instance, project } => {
            update(context, place, &instance, project.as_deref()).await
        }
        ContentAction::Enable { instance, target } => {
            toggle(context, place, &instance, &target, true)
        }
        ContentAction::Disable { instance, target } => {
            toggle(context, place, &instance, &target, false)
        }
        ContentAction::Remove { instance, project } => remove(context, place, &instance, &project),
    }
}

pub fn content_files(
    paths: &Paths,
    id: &InstanceId,
    side: Side,
    place: &ContentPlace,
) -> kiri_core::Result<ContentFiles> {
    let (directory, manifest) = match (place.kind, &place.world) {
        (ContentKind::Mod, _) => (paths.instance_mods_dir(id), paths.instance_mods_json(id)),
        (ContentKind::Plugin, _) => (
            paths.instance_plugins_dir(id),
            paths.instance_plugins_json(id),
        ),
        (ContentKind::ResourcePack, _) => (
            paths.instance_game_dir(id).join("resourcepacks"),
            paths.instance_dir(id).join("resourcepacks.json"),
        ),
        (ContentKind::ShaderPack, _) => (
            paths.instance_game_dir(id).join("shaderpacks"),
            paths.instance_dir(id).join("shaderpacks.json"),
        ),
        (ContentKind::DataPack, world) => {
            let world = world::find(paths, id, side, world.as_deref().unwrap_or_default())?;
            let directory = paths.instance_worlds_dir(id, side).join(world.directory);
            (
                directory.join("datapacks"),
                directory.join("kiri-datapacks.json"),
            )
        }
    };
    Ok(ContentFiles {
        kind: place.kind,
        directory,
        manifest,
        store: Store::new(paths.store()),
    })
}

pub fn content_places(
    paths: &Paths,
    id: &InstanceId,
    side: Side,
) -> kiri_core::Result<Vec<ContentPlace>> {
    let shared = [
        ContentKind::Mod,
        ContentKind::Plugin,
        ContentKind::ResourcePack,
        ContentKind::ShaderPack,
    ]
    .map(|kind| ContentPlace { kind, world: None });
    let datapacks = world::list(paths, id, side)?
        .into_iter()
        .map(|world| ContentPlace {
            kind: ContentKind::DataPack,
            world: Some(world.directory),
        });
    Ok(shared.into_iter().chain(datapacks).collect())
}

/// Only warns when Modrinth cannot be asked, because the files work without it.
pub async fn adopt_unmanaged(
    context: &Context,
    id: &InstanceId,
    side: Side,
) -> Result<Vec<AdoptedContent>> {
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let is_json = context.is_json();
    let (events, _receiver) = unbounded_channel();
    let mut results = Vec::new();
    for place in content_places(context.paths(), id, side)? {
        let files = content_files(context.paths(), id, side, &place)?;
        let adopted = ModManager::new(context.client()?, files, &events)
            .adopt_unmanaged()
            .await;
        match adopted {
            Ok(adopted) if adopted.is_empty() => {}
            Ok(adopted) => {
                if !is_json {
                    println!(
                        "{} {}",
                        style.info(&format!(
                            "recognized {} {}(s)",
                            adopted.len(),
                            place.kind.name()
                        )),
                        style.muted("(they can be updated)"),
                    );
                }
                results.push(AdoptedContent {
                    kind: place.kind.id(),
                    world: place.world,
                    count: adopted.len(),
                });
            }
            Err(error) => {
                tracing::warn!(%error, "could not look up the imported files, they will not get updates");
                return Ok(results);
            }
        }
    }

    Ok(results)
}

/// The game can pick up new packs while it runs, but not new mods.
fn require_stopped_for_mods(
    paths: &Paths,
    kind: ContentKind,
    instance: &Instance,
) -> kiri_core::Result<Option<FileLock>> {
    matches!(kind, ContentKind::Mod | ContentKind::Plugin)
        .then(|| require_stopped(paths, instance))
        .transpose()
}

fn mod_loader(kind: ContentKind, instance: &Instance) -> Result<Option<LoaderKind>, ModError> {
    let loader = instance.loader.as_ref().map(|loader| loader.kind);
    match kind {
        ContentKind::Mod => match loader {
            None => Err(ModError::VanillaInstance {
                instance: instance.name.clone(),
            }),
            Some(kind) if kind.is_plugin_loader() => Err(ModError::ModsUnsupported {
                instance: instance.name.clone(),
                loader: kind,
            }),
            Some(kind) => Ok(Some(kind)),
        },
        ContentKind::Plugin => match loader {
            Some(kind) if kind.is_plugin_loader() => Ok(Some(kind)),
            other => Err(ModError::PluginsUnsupported {
                instance: instance.name.clone(),
                loader: other,
            }),
        },
        _ => Ok(loader),
    }
}

async fn search(context: &Context, kind: ContentKind, query: &str) -> Result<()> {
    let client = ModrinthClient::new(context.client()?);
    let response = client.search(query, kind, None, None, SEARCH_LIMIT).await?;
    if context.is_json() {
        let hits: Vec<SearchHitJson> = response.hits.into_iter().map(SearchHitJson::from).collect();
        return json::print(&hits);
    }

    let theme = context.theme().current();
    if response.hits.is_empty() {
        let style = Style::stdout(&theme);
        println!("{}", style.muted(&format!("no {}s found", kind.name())));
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

fn list(context: &Context, place: &ContentPlace, instance_name: &str) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let listed = list_mods(&content_files(
        context.paths(),
        &instance.id,
        instance.side,
        place,
    )?)?;
    if context.is_json() {
        let items: Vec<ContentListItemJson> = listed
            .managed
            .into_iter()
            .map(|item| {
                let entry = item.entry;
                let version = entry.version().to_owned();
                let (project_id, version_id) = match entry.modrinth {
                    Some(source) => (Some(source.project_id), Some(source.version_id)),
                    None => (None, None),
                };
                ContentListItemJson::Managed(ManagedContentJson {
                    managed: true,
                    slug: entry.slug,
                    title: entry.title,
                    version,
                    filename: entry.filename,
                    sha1: entry.sha1,
                    size: entry.size,
                    dependency: entry.dependency,
                    enabled: item.enabled,
                    project_id,
                    version_id,
                })
            })
            .chain(listed.unmanaged.into_iter().map(|item| {
                ContentListItemJson::Unmanaged(UnmanagedContentJson {
                    managed: false,
                    filename: item.filename,
                    enabled: item.enabled,
                })
            }))
            .collect();
        return json::print(&items);
    }

    let theme = context.theme().current();
    if listed.managed.is_empty() && listed.unmanaged.is_empty() {
        let style = Style::stdout(&theme);
        println!(
            "{}",
            style.muted(&format!("no {}s installed", place.kind.name()))
        );
        return Ok(());
    }

    let mut rows: Vec<Vec<String>> = listed
        .managed
        .into_iter()
        .map(|item| {
            let entry = item.entry;
            let version = entry.version().to_owned();
            let mut row = vec![entry.slug, version, entry.filename];
            if entry.dependency {
                row.push("dependency".to_owned());
            }

            if !item.enabled {
                row.push("disabled".to_owned());
            }

            row
        })
        .collect();
    for item in listed.unmanaged {
        let mut row = vec![item.filename, "unmanaged".to_owned()];
        if !item.enabled {
            row.push("disabled".to_owned());
        }

        rows.push(row);
    }

    let rendered = format::table(&rows, &theme, io::stdout().is_terminal());
    let mut out = io::stdout().lock();
    out.write_all(rendered.as_bytes())?;
    Ok(out.flush()?)
}

async fn install(
    context: &Context,
    place: &ContentPlace,
    instance_name: &str,
    project: &str,
    version: Option<&str>,
) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let loader = mod_loader(place.kind, instance)?;
    let _stopped = require_stopped_for_mods(context.paths(), place.kind, instance)?;
    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let result = ModManager::new(
        context.client()?,
        content_files(context.paths(), &instance.id, instance.side, place)?,
        &events,
    )
    .install(project, version, &instance.version, loader)
    .await;
    drop(events);
    let outcome = result?;
    let _ = summary.await?;

    print_installed(context, outcome, place.kind, &Style::stdout(&theme))
}

async fn add(
    context: &Context,
    place: &ContentPlace,
    instance_name: &str,
    files: &[PathBuf],
) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let _stopped = require_stopped_for_mods(context.paths(), place.kind, instance)?;
    let (events, _receiver) = unbounded_channel();
    let outcome = ModManager::new(
        context.client()?,
        content_files(context.paths(), &instance.id, instance.side, place)?,
        &events,
    )
    .add_files(files)
    .await?;
    let theme = context.theme().current();
    print_installed(context, outcome, place.kind, &Style::stdout(&theme))
}

fn print_installed(
    context: &Context,
    outcome: InstallOutcome,
    kind: ContentKind,
    style: &Style,
) -> Result<()> {
    if context.is_json() {
        let items: Vec<InstalledContentJson<'_>> = outcome
            .installed
            .iter()
            .map(InstalledContentJson::from)
            .collect();
        return json::print(&items);
    }

    for entry in outcome.installed {
        let label = if entry.dependency {
            "installed dependency".to_owned()
        } else {
            format!("installed {}", kind.name())
        };
        println!(
            "{} {} {}",
            style.info(&label),
            style.accent(&entry.slug),
            style.muted(entry.version()),
        );
    }

    Ok(())
}

async fn update(
    context: &Context,
    place: &ContentPlace,
    instance_name: &str,
    project: Option<&str>,
) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let loader = mod_loader(place.kind, instance)?;
    let _stopped = require_stopped(context.paths(), instance)?;
    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let result = ModManager::new(
        context.client()?,
        content_files(context.paths(), &instance.id, instance.side, place)?,
        &events,
    )
    .update(project, &instance.version, loader)
    .await;
    drop(events);
    let outcome = result?;
    let _ = summary.await?;

    if context.is_json() {
        return json::print(&ContentUpdateJson {
            updated: outcome
                .updated
                .iter()
                .map(|updated| ContentUpdateItemJson {
                    slug: &updated.slug,
                    from_version: &updated.from_version,
                    to_version: &updated.to_version,
                })
                .collect(),
            up_to_date: outcome.up_to_date,
            skipped: outcome
                .skipped
                .iter()
                .map(|(slug, reason)| ContentSkippedJson { slug, reason })
                .collect(),
        });
    }

    let style = Style::stdout(&theme);
    for updated in &outcome.updated {
        println!(
            "{} {} {}",
            style.info("updated"),
            style.accent(&updated.slug),
            style.muted(&format!(
                "{} -> {}",
                updated.from_version, updated.to_version
            )),
        );
    }

    for (slug, reason) in &outcome.skipped {
        println!(
            "{} {} {}",
            style.warning("skipped"),
            style.accent(slug),
            style.muted(reason),
        );
    }

    if outcome.updated.is_empty() && outcome.skipped.is_empty() {
        println!(
            "{}",
            style.muted(&format!("all {}s are up to date", place.kind.name()))
        );
    }

    Ok(())
}

pub fn toggle_message(
    name: &str,
    enabled: bool,
    changed: bool,
    theme: &Theme,
    colored: bool,
) -> String {
    let style = theme.style(colored);
    if !changed {
        let status = if enabled {
            "is already enabled"
        } else {
            "is already disabled"
        };
        return format!("{} {}", style.accent(name), style.muted(status));
    }

    if enabled {
        format!("{} {}", style.accent(name), style.info("enabled"))
    } else {
        format!("{} {}", style.accent(name), style.error("disabled"))
    }
}

fn toggle(
    context: &Context,
    place: &ContentPlace,
    instance_name: &str,
    target: &str,
    enabled: bool,
) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let _stopped = require_stopped(context.paths(), instance)?;
    let (events, _receiver) = unbounded_channel();
    let manager = ModManager::new(
        context.client()?,
        content_files(context.paths(), &instance.id, instance.side, place)?,
        &events,
    );
    let outcome = if enabled {
        manager.enable(target)?
    } else {
        manager.disable(target)?
    };
    if context.is_json() {
        return json::print(&ContentToggleJson {
            name: &outcome.name,
            filename: &outcome.filename,
            enabled: outcome.enabled,
            changed: outcome.changed,
        });
    }

    let theme = context.theme().current();
    println!(
        "{}",
        toggle_message(
            &outcome.name,
            enabled,
            outcome.changed,
            &theme,
            io::stdout().is_terminal(),
        )
    );
    Ok(())
}

fn remove(
    context: &Context,
    place: &ContentPlace,
    instance_name: &str,
    project: &str,
) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let instance = find(&instances, instance_name)?;
    let _stopped = require_stopped(context.paths(), instance)?;
    let (events, _receiver) = unbounded_channel();
    let removed = ModManager::new(
        context.client()?,
        content_files(context.paths(), &instance.id, instance.side, place)?,
        &events,
    )
    .remove(project)?;
    if context.is_json() {
        return json::print(&ContentRemovedJson {
            name: &removed.name,
            filename: &removed.filename,
            managed: removed.managed,
        });
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {}",
        style.warning(&format!("removed {}", place.kind.name())),
        style.accent(&removed.name),
    );
    Ok(())
}

fn installed(kind: ContentKind, describe: fn(&str, bool) -> Option<String>) -> Words {
    Words::new().suggests(move |ctx: Ctx| {
        let listed = ctx
            .source
            .instance(ctx.get::<String>("instance"))
            .and_then(|instance| {
                content_files(
                    &ctx.source.paths,
                    &instance.id,
                    instance.side,
                    &place(ctx, kind),
                )
                .ok()
            })
            .and_then(|files| list_mods(&files).ok());
        let Some(listed) = listed else {
            return Vec::new();
        };

        let managed = listed.managed.iter().filter_map(|item| {
            describe(item.entry.version(), item.enabled)
                .map(|description| Suggestion::described(&item.entry.slug, description))
        });
        let unmanaged = listed.unmanaged.iter().filter_map(|item| {
            describe("unmanaged", item.enabled)
                .map(|description| Suggestion::described(&item.filename, description))
        });
        managed.chain(unmanaged).collect()
    })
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

fn place(ctx: Ctx, kind: ContentKind) -> ContentPlace {
    ContentPlace {
        kind,
        world: (kind == ContentKind::DataPack).then(|| string(ctx, "world")),
    }
}

fn acting(ctx: Ctx, kind: ContentKind, action: ContentAction) -> Action {
    Action::Content(place(ctx, kind), action)
}

fn in_place(kind: ContentKind, attach: impl FnOnce(Node) -> Node) -> Node {
    let instance = Command::arg("instance", instance_names()).help("Instance name");
    if kind == ContentKind::DataPack {
        instance.then(attach(
            Command::arg("world", world_names()).help("World directory name"),
        ))
    } else {
        attach(instance)
    }
}

pub(crate) fn mod_command() -> Node {
    command("mod", ContentKind::Mod, "Manage the mods of an instance")
        .alias("mods")
        .alias("m")
}

pub(crate) fn plugin_command() -> Node {
    command(
        "plugin",
        ContentKind::Plugin,
        "Manage the plugins of a server",
    )
    .alias("plugins")
    .alias("pl")
}

pub(crate) fn resource_pack_command() -> Node {
    command(
        "resourcepack",
        ContentKind::ResourcePack,
        "Manage the resource packs of an instance",
    )
    .alias("resourcepacks")
    .alias("rp")
}

pub(crate) fn shader_pack_command() -> Node {
    command(
        "shader",
        ContentKind::ShaderPack,
        "Manage the shader packs of an instance",
    )
    .alias("shaders")
    .alias("shaderpack")
}

pub(crate) fn data_pack_command() -> Node {
    command(
        "datapack",
        ContentKind::DataPack,
        "Manage the datapacks of a world",
    )
    .alias("datapacks")
    .alias("dp")
}

fn command(name: &str, kind: ContentKind, help: &str) -> Node {
    Command::literal(name)
        .help(help)
        .then(
            Command::literal("search")
                .alias("s")
                .alias("find")
                .help("Search Modrinth")
                .then(
                    Command::arg("query", Many::new(Word::new()))
                        .help("Search query")
                        .executes(move |ctx| {
                            let query = ctx.get::<Vec<String>>("query").join(" ");
                            let place = ContentPlace { kind, world: None };
                            Ok(Action::Content(place, ContentAction::Search { query }))
                        }),
                ),
        )
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List what is installed")
                .then(in_place(kind, |node| {
                    node.executes(move |ctx| {
                        let instance = string(ctx, "instance");
                        Ok(acting(ctx, kind, ContentAction::List { instance }))
                    })
                })),
        )
        .then(
            Command::literal("install")
                .alias("i")
                .help("Install from Modrinth")
                .then(in_place(kind, |node| {
                    let installing = move |ctx: Ctx, version| {
                        acting(
                            ctx,
                            kind,
                            ContentAction::Install {
                                instance: string(ctx, "instance"),
                                project: string(ctx, "project"),
                                version,
                            },
                        )
                    };
                    node.then(
                        Command::arg("project", Word::new())
                            .help("Modrinth project slug or id")
                            .executes(move |ctx| Ok(installing(ctx, None)))
                            .then(
                                Command::arg("version", Word::new())
                                    .help("Optional version id or version number")
                                    .executes(move |ctx| {
                                        Ok(installing(ctx, Some(string(ctx, "version"))))
                                    }),
                            ),
                    )
                })),
        )
        .then(
            Command::literal("add")
                .help("Add files from this computer")
                .then(in_place(kind, |node| {
                    node.then(
                        Command::arg("files", Many::new(FilePath))
                            .help(format!("Paths of {} files", kind.extension()))
                            .executes(move |ctx| {
                                let action = ContentAction::Add {
                                    instance: string(ctx, "instance"),
                                    files: ctx
                                        .get::<Vec<String>>("files")
                                        .iter()
                                        .map(PathBuf::from)
                                        .collect(),
                                };
                                Ok(acting(ctx, kind, action))
                            }),
                    )
                })),
        )
        .then(
            Command::literal("update")
                .alias("up")
                .alias("upgrade")
                .help("Update one or everything")
                .then(in_place(kind, |node| {
                    let updating = move |ctx: Ctx, project| {
                        let instance = string(ctx, "instance");
                        acting(ctx, kind, ContentAction::Update { instance, project })
                    };
                    let updatable = installed(kind, |version, _| {
                        (!matches!(version, "local" | "unmanaged")).then(|| version.to_owned())
                    });
                    node.executes(move |ctx| Ok(updating(ctx, None))).then(
                        Command::arg("project", updatable)
                            .help("Slug or project id")
                            .executes(move |ctx| Ok(updating(ctx, Some(string(ctx, "project"))))),
                    )
                })),
        )
        .then(
            Command::literal("enable")
                .alias("en")
                .alias("on")
                .help("Enable a disabled one")
                .then(in_place(kind, |node| {
                    let disabled = installed(kind, |version, enabled| {
                        (!enabled).then(|| version.to_owned())
                    });
                    node.then(
                        Command::arg("target", disabled)
                            .help("Slug, project id, or filename")
                            .executes(move |ctx| {
                                let action = ContentAction::Enable {
                                    instance: string(ctx, "instance"),
                                    target: string(ctx, "target"),
                                };
                                Ok(acting(ctx, kind, action))
                            }),
                    )
                })),
        )
        .then(
            Command::literal("disable")
                .alias("dis")
                .alias("off")
                .help("Disable one without removing it")
                .then(in_place(kind, |node| {
                    let enabled =
                        installed(kind, |version, enabled| enabled.then(|| version.to_owned()));
                    node.then(
                        Command::arg("target", enabled)
                            .help("Slug, project id, or filename")
                            .executes(move |ctx| {
                                let action = ContentAction::Disable {
                                    instance: string(ctx, "instance"),
                                    target: string(ctx, "target"),
                                };
                                Ok(acting(ctx, kind, action))
                            }),
                    )
                })),
        )
        .then(
            Command::literal("remove")
                .alias("rm")
                .alias("del")
                .alias("uninstall")
                .help("Remove one")
                .then(in_place(kind, |node| {
                    let removable = installed(kind, |version, enabled| {
                        Some(if enabled {
                            version.to_owned()
                        } else {
                            format!("{version} · disabled")
                        })
                    });
                    node.then(
                        Command::arg("project", removable)
                            .help("Slug, project id, or filename")
                            .executes(move |ctx| {
                                let action = ContentAction::Remove {
                                    instance: string(ctx, "instance"),
                                    project: string(ctx, "project"),
                                };
                                Ok(acting(ctx, kind, action))
                            }),
                    )
                })),
        )
}
