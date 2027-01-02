use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};
use kiri_command::{Argument, Command, Reader, Suggestion};
use kiri_core::{
    Error as CoreError,
    game_lock::require_stopped,
    install::Installer,
    instance::{Instance, InstanceId},
    manifest::{
        ContentSource, ContentSpec, InstanceManifest, Manifest,
        reconcile::{
            FileSyncAction, FilesSyncPlan, InstancePlanKind, OptionsSyncPlan, ServersSyncPlan,
            SettingChange, apply_files, apply_options, apply_servers, apply_settings,
            ensure_matching_side, new_instance, plan_files, plan_instance, plan_options,
            plan_servers,
        },
        resolve_manifest_path, resolve_relative,
    },
    paths::Paths,
    registry::instance::InstanceRegistry,
    world,
};
use kiri_fs::FileLock;
use kiri_loader::{fabric, forge, neoforge, paper, quilt};
use kiri_meta::{
    loader::{Loader, LoaderKind},
    side::Side,
};
use kiri_mods::{
    content::{ContentFiles, ContentKind},
    manager::ModManager,
    manifest::ModManifest,
    store::Store,
    sync::{ContentSyncPlan, DesiredContent, DesiredSource, SyncOptions},
};
use kiri_registry::PersistedRegistry;
use serde::Serialize;
use tokio::sync::mpsc::unbounded_channel;

use crate::{
    command::{
        Ctx, Node,
        action::{Action, ContentPlace, LoaderChoice, SyncAction},
        candidates::Candidates,
        content::content_files,
        install::{StatusOutput, install, install_loader, spawn_summary, verify_version},
        path_complete,
    },
    context::Context,
    theme::{Style, Theme},
    ui::json::{self, path_string},
};

#[derive(Clone, Debug, Default)]
pub struct SyncEndpoints {
    pub modrinth_url: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SettingChangeJson<'a> {
    field: &'static str,
    from: &'a str,
    to: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OptionChangeJson<'a> {
    key: &'a str,
    from: Option<&'a str>,
    to: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OptionsReportJson<'a> {
    changes: Vec<OptionChangeJson<'a>>,
    unchanged: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerEntryJson<'a> {
    name: &'a str,
    address: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServerUpdateJson<'a> {
    name: &'a str,
    from: &'a str,
    to: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ServersReportJson<'a> {
    added: Vec<ServerEntryJson<'a>>,
    updated: Vec<ServerUpdateJson<'a>>,
    unchanged: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FilesReportJson<'a> {
    created: Vec<&'a str>,
    updated: Vec<&'a str>,
    unchanged: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentInstallJson<'a> {
    slug: &'a str,
    version: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentUpdateJson<'a> {
    slug: &'a str,
    from_version: &'a str,
    to_version: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentEntryJson<'a> {
    slug: &'a str,
    version: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentToggleJson<'a> {
    slug: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentUnmanagedJson<'a> {
    filename: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentSyncReportJson<'a> {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    world: Option<&'a str>,
    installed: Vec<ContentInstallJson<'a>>,
    updated: Vec<ContentUpdateJson<'a>>,
    repaired: Vec<ContentInstallJson<'a>>,
    new_dependencies: Vec<ContentEntryJson<'a>>,
    toggled: Vec<ContentToggleJson<'a>>,
    removed: Vec<ContentEntryJson<'a>>,
    orphaned_dependencies: Vec<ContentEntryJson<'a>>,
    unchanged: usize,
    unmanaged: Vec<ContentUnmanagedJson<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstanceSyncReportJson<'a> {
    name: &'a str,
    side: Side,
    action: &'static str,
    version: &'a str,
    loader: Option<&'a Loader>,
    settings: Vec<SettingChangeJson<'a>>,
    options: OptionsReportJson<'a>,
    servers: ServersReportJson<'a>,
    files: FilesReportJson<'a>,
    content: Vec<ContentSyncReportJson<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SyncReportJson<'a> {
    path: String,
    dry_run: bool,
    instances: Vec<InstanceSyncReportJson<'a>>,
}

struct PlannedContentPlace {
    place: ContentPlace,
    plan: ContentSyncPlan,
}

impl PlannedContentPlace {
    fn label(&self) -> String {
        match &self.place.world {
            Some(world) => format!("{}s of {world}", self.place.kind.name()),
            None => format!("{}s", self.place.kind.name()),
        }
    }
}

struct PlannedInstanceSync {
    spec: InstanceManifest,
    existing: Option<Instance>,
    resolved_loader: Option<Loader>,
    instance_plan: InstancePlanKind,
    options_plan: OptionsSyncPlan,
    servers_plan: ServersSyncPlan,
    files_plan: FilesSyncPlan,
    content_plans: Vec<PlannedContentPlace>,
}

impl PlannedInstanceSync {
    fn has_any_changes(&self) -> bool {
        self.instance_plan.has_changes()
            || !self.options_plan.is_empty()
            || !self.servers_plan.is_empty()
            || self.files_plan.has_changes()
            || self
                .content_plans
                .iter()
                .any(|place| place.plan.has_changes())
    }

    fn action_label(&self) -> &'static str {
        match self.instance_plan {
            InstancePlanKind::Create => "created",
            InstancePlanKind::Update(_) => "updated",
            InstancePlanKind::Unchanged if self.has_any_changes() => "updated",
            InstancePlanKind::Unchanged => "unchanged",
        }
    }
}

pub async fn execute(context: &Context, action: SyncAction) -> Result<()> {
    execute_with_endpoints(context, action, &SyncEndpoints::default()).await
}

pub async fn execute_with_endpoints(
    context: &Context,
    action: SyncAction,
    endpoints: &SyncEndpoints,
) -> Result<()> {
    let manifest_path = resolve_manifest_path(action.path.as_deref());
    let loaded = Manifest::load(&manifest_path)?;
    let selected = loaded.manifest.select(&action.instances)?;

    let mut registry = InstanceRegistry::load(context.paths())?;
    let paths = context.paths();

    // Pre-flight: check side compatibility and acquire running-instance locks for all existing targets.
    let mut held_locks: Vec<FileLock> = Vec::new();
    for spec in &selected {
        if let Some(existing) = registry.entries().get(&spec.name) {
            ensure_matching_side(existing, spec)?;
            if !action.dry_run {
                held_locks.push(require_stopped(paths, existing)?);
            }
        }
    }

    // Phase 1: Plan every target instance before mutating anything on disk.
    let mut plans = Vec::with_capacity(selected.len());
    for spec in selected {
        let existing = registry.entries().get(&spec.name).cloned();
        let planned = plan_instance_sync(
            context,
            &loaded.base_dir,
            spec,
            existing,
            &action,
            endpoints,
        )
        .await?;
        plans.push(planned);
    }

    let theme = context.theme().current();
    let status = context.status_output();
    if action.dry_run {
        if context.is_json() {
            return print_json_report(&loaded.path, true, &plans);
        }

        let style = Style::stdout(&theme);
        for plan in &plans {
            print_instance_report(plan, true, &style);
        }
        println!("{}", style.muted("dry run: no changes made"));
        return Ok(());
    }

    // Phase 2: Apply each planned instance sync.
    for plan in &plans {
        apply_instance_sync(
            context,
            &mut registry,
            plan,
            action.offline,
            endpoints,
            &theme,
            status,
        )
        .await?;
    }

    drop(held_locks);

    if context.is_json() {
        return print_json_report(&loaded.path, false, &plans);
    }

    let style = Style::stdout(&theme);
    for plan in &plans {
        print_instance_report(plan, false, &style);
    }

    Ok(())
}

async fn plan_instance_sync(
    context: &Context,
    base_dir: &Path,
    spec: &InstanceManifest,
    existing: Option<Instance>,
    action: &SyncAction,
    endpoints: &SyncEndpoints,
) -> Result<PlannedInstanceSync> {
    let paths = context.paths();
    let resolved_loader = resolve_target_loader(
        context,
        spec,
        existing.as_ref(),
        action.upgrade,
        action.offline,
    )
    .await?;

    if action.offline {
        verify_offline_platform(context, spec.side, &spec.version, resolved_loader.as_ref())
            .await?;
    } else if !paths.version_json(&spec.version).is_file() {
        verify_version(context, &spec.version).await?;
    }

    let instance_plan = plan_instance(existing.as_ref(), spec, resolved_loader.as_ref())?;
    let existing_id = existing.as_ref().map(|inst| &inst.id);
    let existing_game_dir = existing_id.map(|id| paths.instance_game_dir(id));
    let options_plan = plan_options(paths, existing_id, spec.side, &spec.options)?;
    let servers_plan = plan_servers(paths, existing_id, &spec.servers)?;
    let files_plan = plan_files(
        base_dir,
        existing_game_dir.as_deref(),
        spec.overrides.as_deref(),
        &spec.files,
    )?;

    let platform_changed = existing.as_ref().is_some_and(|inst| {
        inst.version != spec.version
            || inst.loader.as_ref().map(|l| l.kind) != resolved_loader.as_ref().map(|l| l.kind)
    });
    let sync_options = SyncOptions {
        upgrade: action.upgrade,
        keep_extra: action.keep_extra,
        offline: action.offline,
        platform_changed,
    };
    let target_loader_kind = resolved_loader.as_ref().map(|loader| loader.kind);

    let content_plans = plan_all_content(
        context,
        base_dir,
        spec,
        existing.as_ref(),
        target_loader_kind,
        &files_plan,
        sync_options,
        endpoints,
    )
    .await?;

    Ok(PlannedInstanceSync {
        spec: spec.clone(),
        existing,
        resolved_loader,
        instance_plan,
        options_plan,
        servers_plan,
        files_plan,
        content_plans,
    })
}

#[allow(clippy::too_many_arguments)]
async fn plan_all_content(
    context: &Context,
    base_dir: &Path,
    spec: &InstanceManifest,
    existing: Option<&Instance>,
    target_loader_kind: Option<LoaderKind>,
    files_plan: &FilesSyncPlan,
    options: SyncOptions,
    endpoints: &SyncEndpoints,
) -> Result<Vec<PlannedContentPlace>> {
    let paths = context.paths();
    let virtual_id = InstanceId::generate();
    let (events, _rx) = unbounded_channel();
    let mut results = Vec::new();

    let fixed_places: [(ContentKind, &BTreeMap<String, ContentSpec>, bool); 4] = [
        (ContentKind::Mod, &spec.mods, true),
        (ContentKind::Plugin, &spec.plugins, true),
        (
            ContentKind::ResourcePack,
            &spec.resourcepacks,
            spec.side.is_client(),
        ),
        (
            ContentKind::ShaderPack,
            &spec.shaderpacks,
            spec.side.is_client(),
        ),
    ];

    for (kind, map, applicable) in fixed_places {
        let place = ContentPlace { kind, world: None };
        let files = match existing {
            Some(inst) => content_files(paths, &inst.id, inst.side, &place)?,
            None => empty_content_files(paths, &virtual_id, kind),
        };
        let has_existing_managed = existing.is_some()
            && ModManifest::load(&files.manifest)?
                .entries()
                .iter()
                .next()
                .is_some();
        if !applicable && !has_existing_managed {
            continue;
        }
        if map.is_empty() && !has_existing_managed {
            continue;
        }

        let desired = to_desired_content(base_dir, map);
        let plan = build_mod_manager(context, files, &events, endpoints)?
            .plan_sync(&desired, &spec.version, target_loader_kind, options)
            .await?;
        if !plan.is_empty() {
            results.push(PlannedContentPlace { place, plan });
        }
    }

    for (world_name, map) in &spec.datapacks {
        let (resolved_world, files) = match existing {
            Some(inst) => match world::find(paths, &inst.id, inst.side, world_name) {
                Ok(found) => {
                    let place = ContentPlace {
                        kind: ContentKind::DataPack,
                        world: Some(found.directory.clone()),
                    };
                    let files = content_files(paths, &inst.id, inst.side, &place)?;
                    (found.directory, files)
                }
                Err(CoreError::NotFound { what: "world", .. })
                    if files_plan.creates_world(spec.side, world_name) =>
                {
                    (
                        world_name.clone(),
                        empty_content_files(paths, &virtual_id, ContentKind::DataPack),
                    )
                }
                Err(error) => return Err(error.into()),
            },
            None => {
                if !files_plan.creates_world(spec.side, world_name) {
                    return Err(CoreError::NotFound {
                        what: "world",
                        name: world_name.clone(),
                    }
                    .into());
                }
                (
                    world_name.clone(),
                    empty_content_files(paths, &virtual_id, ContentKind::DataPack),
                )
            }
        };

        let desired = to_desired_content(base_dir, map);
        let plan = build_mod_manager(context, files, &events, endpoints)?
            .plan_sync(&desired, &spec.version, target_loader_kind, options)
            .await?;
        if !plan.is_empty() {
            results.push(PlannedContentPlace {
                place: ContentPlace {
                    kind: ContentKind::DataPack,
                    world: Some(resolved_world),
                },
                plan,
            });
        }
    }

    Ok(results)
}

async fn apply_instance_sync(
    context: &Context,
    registry: &mut InstanceRegistry,
    planned: &PlannedInstanceSync,
    offline: bool,
    endpoints: &SyncEndpoints,
    theme: &Theme,
    status: StatusOutput,
) -> Result<()> {
    let spec = &planned.spec;

    if !offline {
        ensure_platform_installed(
            context,
            spec,
            planned.existing.as_ref(),
            planned.resolved_loader.as_ref(),
            status,
        )
        .await?;
    }

    let created_fresh = planned.existing.is_none();
    let target_instance = if created_fresh {
        let created = new_instance(spec, planned.resolved_loader.clone());
        registry.add(created.clone())?;
        created
    } else {
        let existing = planned.existing.as_ref().expect("checked existing");
        if planned.instance_plan.has_changes() {
            registry.update(&existing.name, |inst| {
                apply_settings(inst, spec, planned.resolved_loader.clone());
            })?;
        }
        registry
            .entries()
            .get(&existing.name)
            .expect("instance exists")
            .clone()
    };

    let apply_result =
        apply_instance_contents(context, &target_instance, planned, endpoints, theme).await;
    if let Err(error) = apply_result {
        if created_fresh {
            let _ = registry.remove(&target_instance.name);
        }
        return Err(error);
    }

    Ok(())
}

async fn apply_instance_contents(
    context: &Context,
    instance: &Instance,
    planned: &PlannedInstanceSync,
    endpoints: &SyncEndpoints,
    theme: &Theme,
) -> Result<()> {
    let paths = context.paths();
    let game_dir = paths.instance_game_dir(&instance.id);

    // Apply overrides/files first so any worlds declared via overrides exist before datapacks.
    if planned.files_plan.has_changes() {
        let _ = apply_files(&game_dir, &planned.files_plan)?;
    }

    if !planned.spec.options.is_empty() {
        let _ = apply_options(paths, &instance.id, instance.side, &planned.spec.options)?;
    }

    if !planned.spec.servers.is_empty() {
        let _ = apply_servers(paths, &instance.id, &planned.spec.servers)?;
    }

    for content in &planned.content_plans {
        if !content.plan.has_changes() {
            continue;
        }
        let files = content_files(paths, &instance.id, instance.side, &content.place)?;
        let (events, receiver) = unbounded_channel();
        let summary = spawn_summary(receiver, theme.clone());
        let manager = build_mod_manager(context, files, &events, endpoints)?;
        let result = manager.apply_sync(&content.plan).await;
        drop(events);
        let _ = result?;
        let _ = summary.await?;
    }

    Ok(())
}

async fn ensure_platform_installed(
    context: &Context,
    spec: &InstanceManifest,
    existing: Option<&Instance>,
    resolved_loader: Option<&Loader>,
    status: StatusOutput,
) -> Result<()> {
    let (events, _rx) = unbounded_channel();
    let vanilla_intact = Installer::new(context.client()?, context.paths(), &events)
        .with_side(spec.side)
        .verify_installed(&spec.version)
        .await;
    let version_changed = existing.is_none_or(|inst| inst.version != spec.version);
    let vanilla = if version_changed || vanilla_intact.is_err() {
        Some(install(context, &spec.version, spec.side, status).await?)
    } else {
        vanilla_intact.ok()
    };

    if let Some(loader) = resolved_loader {
        let loader_changed = existing.is_none_or(|inst| {
            inst.version != spec.version || inst.loader.as_ref() != Some(loader)
        });
        let loader_intact = verify_loader_installed(context, spec.side, &spec.version, loader)
            .await
            .is_ok();
        if loader_changed || !loader_intact {
            let choice = loader_choice_from(loader);
            let _ = install_loader(
                context,
                &spec.version,
                spec.side,
                &choice,
                vanilla.as_ref(),
                spec.java.as_deref(),
                status,
            )
            .await?;
        }
    }

    Ok(())
}

async fn verify_offline_platform(
    context: &Context,
    side: Side,
    version: &str,
    loader: Option<&Loader>,
) -> Result<()> {
    let (events, _rx) = unbounded_channel();
    let _ = Installer::new(context.client()?, context.paths(), &events)
        .with_side(side)
        .verify_installed(version)
        .await?;
    if let Some(loader) = loader {
        verify_loader_installed(context, side, version, loader).await?;
    }
    Ok(())
}

async fn verify_loader_installed(
    context: &Context,
    side: Side,
    game_version: &str,
    loader: &Loader,
) -> Result<()> {
    let (events, _rx) = unbounded_channel();
    let loader_paths = context.paths().loader();
    match (side, loader.kind) {
        (Side::Server, LoaderKind::Forge | LoaderKind::NeoForge | LoaderKind::Paper) => {
            let _ = kiri_loader::load_installed_server(
                &loader_paths,
                &events,
                loader.kind,
                game_version,
                &loader.version,
            )
            .await?;
        }
        _ => {
            let _ = kiri_loader::load_installed(
                &loader_paths,
                &events,
                side,
                loader.kind,
                game_version,
                &loader.version,
            )
            .await?;
        }
    }
    Ok(())
}

async fn resolve_target_loader(
    context: &Context,
    spec: &InstanceManifest,
    existing: Option<&Instance>,
    upgrade: bool,
    offline: bool,
) -> Result<Option<Loader>> {
    let Some(loader_spec) = &spec.loader else {
        return Ok(None);
    };
    if let Some(version) = &loader_spec.version {
        return Ok(Some(Loader {
            kind: loader_spec.kind,
            version: version.clone(),
        }));
    }

    // Unpinned loader: keep existing version when version & loader kind match and --upgrade wasn't requested.
    if !upgrade
        && let Some(inst) = existing
        && inst.version == spec.version
        && let Some(current) = &inst.loader
        && current.kind == loader_spec.kind
    {
        return Ok(Some(current.clone()));
    }

    let loader_paths = context.paths().loader();
    if offline {
        let resolved = resolve_cached_loader(&loader_paths, loader_spec.kind, &spec.version)?;
        return Ok(Some(Loader {
            kind: loader_spec.kind,
            version: resolved,
        }));
    }

    let client = context.client()?;
    let version = match loader_spec.kind {
        LoaderKind::Fabric => {
            let versions = fabric::fetch_versions(client, &loader_paths, &spec.version).await?;
            fabric::resolve_version(&versions, None, &spec.version)?
                .version
                .clone()
        }
        LoaderKind::Forge => {
            let versions = forge::fetch_versions(client, &loader_paths, &spec.version).await?;
            forge::resolve_version(&versions, None, &spec.version)?
                .version
                .clone()
        }
        LoaderKind::Quilt => {
            let versions = quilt::fetch_versions(client, &loader_paths, &spec.version).await?;
            quilt::resolve_version(&versions, None, &spec.version)?
                .version
                .clone()
        }
        LoaderKind::NeoForge => {
            let versions = neoforge::fetch_versions(client, &loader_paths, &spec.version).await?;
            neoforge::resolve_version(&versions, None, &spec.version)?
                .version
                .clone()
        }
        LoaderKind::Paper => {
            let versions = paper::fetch_versions(client, &loader_paths, &spec.version).await?;
            paper::resolve_version(&versions, None, &spec.version)?
                .version
                .clone()
        }
    };
    Ok(Some(Loader {
        kind: loader_spec.kind,
        version,
    }))
}

fn resolve_cached_loader(
    loader_paths: &kiri_loader::LoaderPaths,
    kind: LoaderKind,
    game_version: &str,
) -> Result<String> {
    let resolved = match kind {
        LoaderKind::Fabric => {
            let versions = fabric::cached_versions(loader_paths, game_version);
            fabric::resolve_version(&versions, None, game_version)
                .ok()
                .map(|entry| entry.version.clone())
        }
        LoaderKind::Forge => {
            let versions = forge::cached_versions(loader_paths, game_version);
            forge::resolve_version(&versions, None, game_version)
                .ok()
                .map(|entry| entry.version.clone())
        }
        LoaderKind::Quilt => {
            let versions = quilt::cached_versions(loader_paths, game_version);
            quilt::resolve_version(&versions, None, game_version)
                .ok()
                .map(|entry| entry.version.clone())
        }
        LoaderKind::NeoForge => {
            let versions = neoforge::cached_versions(loader_paths, game_version);
            neoforge::resolve_version(&versions, None, game_version)
                .ok()
                .map(|entry| entry.version.clone())
        }
        LoaderKind::Paper => {
            let versions = paper::cached_versions(loader_paths, game_version);
            paper::resolve_version(&versions, None, game_version)
                .ok()
                .map(|entry| entry.version.clone())
        }
    };
    match resolved {
        Some(version) => Ok(version),
        None => bail!(
            "cannot resolve latest {kind} version for Minecraft {game_version} in offline mode; pin a version in kiri.toml or run without --offline"
        ),
    }
}

fn loader_choice_from(loader: &Loader) -> LoaderChoice {
    match loader.kind {
        LoaderKind::Fabric => LoaderChoice::Fabric(Some(loader.version.clone())),
        LoaderKind::Forge => LoaderChoice::Forge(Some(loader.version.clone())),
        LoaderKind::Quilt => LoaderChoice::Quilt(Some(loader.version.clone())),
        LoaderKind::NeoForge => LoaderChoice::NeoForge(Some(loader.version.clone())),
        LoaderKind::Paper => LoaderChoice::Paper(Some(loader.version.clone())),
    }
}

fn to_desired_content(base_dir: &Path, map: &BTreeMap<String, ContentSpec>) -> Vec<DesiredContent> {
    map.iter()
        .map(|(key, spec)| DesiredContent {
            key: key.clone(),
            source: match &spec.source {
                ContentSource::Modrinth { version } => DesiredSource::Modrinth {
                    version: version.clone(),
                },
                ContentSource::File(path) => {
                    DesiredSource::LocalFile(resolve_relative(base_dir, path))
                }
            },
            enabled: spec.enabled,
        })
        .collect()
}

fn empty_content_files(paths: &Paths, virtual_id: &InstanceId, kind: ContentKind) -> ContentFiles {
    let base = paths.cache().join(format!(".sync-plan-{virtual_id}"));
    ContentFiles {
        kind,
        directory: base.join(kind.id()),
        manifest: base.join(format!("{}.json", kind.id())),
        store: Store::new(paths.store()),
    }
}

fn build_mod_manager<'a>(
    context: &'a Context,
    files: ContentFiles,
    events: &'a tokio::sync::mpsc::UnboundedSender<kiri_net::event::Event>,
    endpoints: &'a SyncEndpoints,
) -> Result<ModManager<'a>> {
    let mut manager = ModManager::new(context.client()?, files, events);
    if let Some(url) = &endpoints.modrinth_url {
        manager = manager.with_base_url(url.as_str());
    }
    Ok(manager)
}

fn print_instance_report(planned: &PlannedInstanceSync, dry_run: bool, style: &Style) {
    let loader_summary = planned
        .resolved_loader
        .as_ref()
        .map_or_else(|| "vanilla".to_owned(), ToString::to_string);
    let side = if planned.spec.side.is_server() {
        ", server"
    } else {
        ""
    };
    let header_verb = match (dry_run, planned.action_label()) {
        (true, "created") => style.info("would create instance"),
        (true, "updated") => style.info("would update instance"),
        (true, _) => style.muted("up to date"),
        (false, "created") => style.info("created instance"),
        (false, "updated") => style.info("synced instance"),
        (false, _) => style.muted("up to date"),
    };
    println!(
        "{header_verb} {} {}",
        style.accent(&planned.spec.name),
        style.muted(&format!(
            "({}, {loader_summary}{side})",
            planned.spec.version
        )),
    );

    if let InstancePlanKind::Update(changes) = &planned.instance_plan {
        for change in changes {
            print_setting_change(change, style);
        }
    }

    for change in &planned.options_plan.changes {
        match &change.from {
            Some(old) => println!(
                "  {} {} {}",
                style.info("option"),
                style.accent(&change.key),
                style.muted(&format!("{old} -> {}", change.to)),
            ),
            None => println!(
                "  {} {} {}",
                style.info("option"),
                style.accent(&change.key),
                style.muted(&format!("= {}", change.to)),
            ),
        }
    }

    for server in &planned.servers_plan.added {
        println!(
            "  {} {} {}",
            style.info("server +"),
            style.accent(&server.name),
            style.muted(&server.address),
        );
    }
    for update in &planned.servers_plan.updated {
        println!(
            "  {} {} {}",
            style.info("server ~"),
            style.accent(&update.name),
            style.muted(&format!("{} -> {}", update.from, update.to)),
        );
    }

    for file in &planned.files_plan.entries {
        match file.action {
            FileSyncAction::Create => {
                println!("  {} {}", style.info("file +"), style.accent(&file.target));
            }
            FileSyncAction::Update => {
                println!("  {} {}", style.info("file ~"), style.accent(&file.target));
            }
            FileSyncAction::Unchanged => {}
        }
    }

    for content in &planned.content_plans {
        if !content.plan.has_changes() && content.plan.unmanaged.is_empty() {
            continue;
        }
        println!("  {}", style.prompt(&format!("{}:", content.label())));
        for item in &content.plan.installs {
            let disabled = if item.enabled { "" } else { " (disabled)" };
            println!(
                "    {} {} {}{disabled}",
                style.info("+"),
                style.accent(&item.entry.slug),
                style.muted(item.entry.version()),
            );
        }
        for item in &content.plan.updates {
            let disabled = if item.enabled { "" } else { " (disabled)" };
            println!(
                "    {} {} {}{disabled}",
                style.info("~"),
                style.accent(&item.target.slug),
                style.muted(&format!(
                    "{} -> {}",
                    item.current.version(),
                    item.target.version()
                )),
            );
        }
        for item in &content.plan.repairs {
            println!(
                "    {} {} {}",
                style.info("repair"),
                style.accent(&item.entry.slug),
                style.muted(item.entry.version()),
            );
        }
        for dep in &content.plan.new_dependencies {
            println!(
                "    {} {} {}",
                style.info("+ dep"),
                style.accent(&dep.slug),
                style.muted(dep.version()),
            );
        }
        for toggle in &content.plan.toggles {
            let state = if toggle.enabled {
                style.info("enable")
            } else {
                style.warning("disable")
            };
            println!("    {state} {}", style.accent(&toggle.slug));
        }
        for removed in &content.plan.removals {
            println!(
                "    {} {} {}",
                style.warning("-"),
                style.accent(&removed.entry.slug),
                style.muted(removed.entry.version()),
            );
        }
        for orphan in &content.plan.orphaned_dependencies {
            println!(
                "    {} {} {}",
                style.warning("- orphan"),
                style.accent(&orphan.entry.slug),
                style.muted(orphan.entry.version()),
            );
        }
        if !content.plan.unmanaged.is_empty() {
            println!(
                "    {}",
                style.muted(&format!(
                    "{} unmanaged file(s) left untouched",
                    content.plan.unmanaged.len()
                )),
            );
        }
    }
}

fn print_setting_change(change: &SettingChange, style: &Style) {
    println!(
        "  {} {} {}",
        style.info("setting"),
        style.accent(change.field),
        style.muted(&format!("{} -> {}", change.from, change.to)),
    );
}

fn print_json_report(path: &Path, dry_run: bool, plans: &[PlannedInstanceSync]) -> Result<()> {
    let instances = plans
        .iter()
        .map(|planned| {
            let settings = match &planned.instance_plan {
                InstancePlanKind::Update(changes) => changes
                    .iter()
                    .map(|change| SettingChangeJson {
                        field: change.field,
                        from: &change.from,
                        to: &change.to,
                    })
                    .collect(),
                InstancePlanKind::Create | InstancePlanKind::Unchanged => Vec::new(),
            };
            let options = OptionsReportJson {
                changes: planned
                    .options_plan
                    .changes
                    .iter()
                    .map(|change| OptionChangeJson {
                        key: &change.key,
                        from: change.from.as_deref(),
                        to: &change.to,
                    })
                    .collect(),
                unchanged: planned.options_plan.unchanged,
            };
            let servers = ServersReportJson {
                added: planned
                    .servers_plan
                    .added
                    .iter()
                    .map(|server| ServerEntryJson {
                        name: &server.name,
                        address: &server.address,
                    })
                    .collect(),
                updated: planned
                    .servers_plan
                    .updated
                    .iter()
                    .map(|update| ServerUpdateJson {
                        name: &update.name,
                        from: &update.from,
                        to: &update.to,
                    })
                    .collect(),
                unchanged: planned.servers_plan.unchanged,
            };
            let files = FilesReportJson {
                created: planned
                    .files_plan
                    .created()
                    .map(|entry| entry.target.as_str())
                    .collect(),
                updated: planned
                    .files_plan
                    .updated()
                    .map(|entry| entry.target.as_str())
                    .collect(),
                unchanged: planned.files_plan.unchanged_count(),
            };
            let content = planned
                .content_plans
                .iter()
                .map(|place| ContentSyncReportJson {
                    kind: place.place.kind.id(),
                    world: place.place.world.as_deref(),
                    installed: place
                        .plan
                        .installs
                        .iter()
                        .map(|item| ContentInstallJson {
                            slug: &item.entry.slug,
                            version: item.entry.version(),
                            enabled: item.enabled,
                        })
                        .collect(),
                    updated: place
                        .plan
                        .updates
                        .iter()
                        .map(|item| ContentUpdateJson {
                            slug: &item.target.slug,
                            from_version: item.current.version(),
                            to_version: item.target.version(),
                            enabled: item.enabled,
                        })
                        .collect(),
                    repaired: place
                        .plan
                        .repairs
                        .iter()
                        .map(|item| ContentInstallJson {
                            slug: &item.entry.slug,
                            version: item.entry.version(),
                            enabled: item.enabled,
                        })
                        .collect(),
                    new_dependencies: place
                        .plan
                        .new_dependencies
                        .iter()
                        .map(|entry| ContentEntryJson {
                            slug: &entry.slug,
                            version: entry.version(),
                        })
                        .collect(),
                    toggled: place
                        .plan
                        .toggles
                        .iter()
                        .map(|toggle| ContentToggleJson {
                            slug: &toggle.slug,
                            enabled: toggle.enabled,
                        })
                        .collect(),
                    removed: place
                        .plan
                        .removals
                        .iter()
                        .map(|item| ContentEntryJson {
                            slug: &item.entry.slug,
                            version: item.entry.version(),
                        })
                        .collect(),
                    orphaned_dependencies: place
                        .plan
                        .orphaned_dependencies
                        .iter()
                        .map(|item| ContentEntryJson {
                            slug: &item.entry.slug,
                            version: item.entry.version(),
                        })
                        .collect(),
                    unchanged: place.plan.unchanged.len(),
                    unmanaged: place
                        .plan
                        .unmanaged
                        .iter()
                        .map(|item| ContentUnmanagedJson {
                            filename: &item.filename,
                            enabled: item.enabled,
                        })
                        .collect(),
                })
                .collect();

            InstanceSyncReportJson {
                name: &planned.spec.name,
                side: planned.spec.side,
                action: planned.action_label(),
                version: &planned.spec.version,
                loader: planned.resolved_loader.as_ref(),
                settings,
                options,
                servers,
                files,
                content,
            }
        })
        .collect();

    json::print(&SyncReportJson {
        path: path_string(path),
        dry_run,
        instances,
    })
}

const SYNC_FLAGS: [(&str, &str); 5] = [
    ("--dry-run", "Show planned changes without making them"),
    (
        "--keep-extra",
        "Keep managed mods, plugins, and packs not listed in the manifest",
    ),
    (
        "--upgrade",
        "Update unpinned loaders and mods/packs (*) to their latest versions",
    ),
    (
        "--offline",
        "Sync using only locally installed versions and cached content",
    ),
    (
        "--instance",
        "Only sync the named instance from the manifest (repeatable)",
    ),
];

struct SyncArgs;

impl Argument<Candidates, Action> for SyncArgs {
    type Value = SyncAction;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> std::result::Result<Self::Value, Self::Error> {
        let mut parsed = SyncAction::default();
        while {
            reader.skip_whitespace();
            !reader.is_at_end()
        } {
            let token = reader.read_token().map_err(|error| error.to_string())?;
            match token.as_str() {
                "--dry-run" => {
                    if parsed.dry_run {
                        return Err("duplicate flag --dry-run".to_owned());
                    }
                    parsed.dry_run = true;
                }
                "--keep-extra" => {
                    if parsed.keep_extra {
                        return Err("duplicate flag --keep-extra".to_owned());
                    }
                    parsed.keep_extra = true;
                }
                "--upgrade" => {
                    if parsed.upgrade {
                        return Err("duplicate flag --upgrade".to_owned());
                    }
                    parsed.upgrade = true;
                }
                "--offline" => {
                    if parsed.offline {
                        return Err("duplicate flag --offline".to_owned());
                    }
                    parsed.offline = true;
                }
                "--instance" => {
                    reader.skip_whitespace();
                    if reader.is_at_end() {
                        return Err("expected a value for --instance".to_owned());
                    }
                    let value = reader.read_token().map_err(|error| error.to_string())?;
                    if value.trim().is_empty() {
                        return Err("--instance cannot be empty".to_owned());
                    }
                    parsed.instances.push(value);
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown sync flag: {other}"));
                }
                other => {
                    if parsed.path.is_some() {
                        return Err(format!(
                            "unexpected argument '{other}': only one manifest path is allowed"
                        ));
                    }
                    if other.trim().is_empty() {
                        return Err("manifest path cannot be empty".to_owned());
                    }
                    parsed.path = Some(PathBuf::from(other));
                }
            }
        }

        if parsed.upgrade && parsed.offline {
            return Err("--upgrade and --offline cannot be used together".to_owned());
        }

        Ok(parsed)
    }

    fn suggest(&self, typed: &str, ctx: Ctx, out: &mut Vec<Suggestion>) {
        let state = scan_sync_state(typed);
        if state.expecting_instance {
            let manifest_path = resolve_manifest_path(state.path.as_deref());
            if let Ok(loaded) = Manifest::load(&manifest_path) {
                for inst in loaded.manifest.instances {
                    let loader = inst
                        .loader
                        .as_ref()
                        .map_or_else(|| "vanilla".to_owned(), ToString::to_string);
                    out.push(Suggestion::described(
                        inst.name,
                        format!("{} · {loader}", inst.version),
                    ));
                }
                return;
            }
            for inst in &ctx.source.instances {
                out.push(Suggestion::new(&inst.name));
            }
            return;
        }

        for (flag, description) in SYNC_FLAGS {
            let allowed = match flag {
                "--dry-run" => !state.dry_run,
                "--keep-extra" => !state.keep_extra,
                "--upgrade" => !state.upgrade && !state.offline,
                "--offline" => !state.offline && !state.upgrade,
                "--instance" => true,
                _ => false,
            };
            if allowed {
                out.push(Suggestion::described(flag, description));
            }
        }

        if state.path.is_none() && !state.current.starts_with('-') {
            out.extend(path_complete::suggest_paths(state.current));
        }
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

struct SyncScanState<'a> {
    expecting_instance: bool,
    current: &'a str,
    path: Option<PathBuf>,
    dry_run: bool,
    keep_extra: bool,
    upgrade: bool,
    offline: bool,
}

fn scan_sync_state(typed: &str) -> SyncScanState<'_> {
    let trailing_space = typed.ends_with(|ch: char| ch.is_whitespace());
    let mut reader = Reader::at(typed, 0);
    let mut tokens = Vec::new();
    while {
        reader.skip_whitespace();
        !reader.is_at_end()
    } {
        let start = reader.cursor();
        let text = match reader.read_token() {
            Ok(token) => token,
            Err(_) => reader.read_rest().to_owned(),
        };
        tokens.push((text, &typed[start..reader.cursor()]));
    }

    let (complete, current) = if trailing_space || tokens.is_empty() {
        (tokens.as_slice(), "")
    } else {
        let last = tokens.last().map_or("", |(_, raw)| *raw);
        (&tokens[..tokens.len() - 1], last)
    };

    let mut state = SyncScanState {
        expecting_instance: false,
        current,
        path: None,
        dry_run: false,
        keep_extra: false,
        upgrade: false,
        offline: false,
    };
    let mut index = 0;
    while index < complete.len() {
        match complete[index].0.as_str() {
            "--dry-run" => {
                state.dry_run = true;
                index += 1;
            }
            "--keep-extra" => {
                state.keep_extra = true;
                index += 1;
            }
            "--upgrade" => {
                state.upgrade = true;
                index += 1;
            }
            "--offline" => {
                state.offline = true;
                index += 1;
            }
            "--instance" => {
                if index + 1 >= complete.len() {
                    state.expecting_instance = true;
                    return state;
                }
                index += 2;
            }
            other if !other.starts_with('-') => {
                if state.path.is_none() {
                    state.path = Some(PathBuf::from(other));
                }
                index += 1;
            }
            _ => index += 1,
        }
    }

    state
}

pub(crate) fn command() -> Node {
    Command::literal("sync")
        .help("Sync instances with a declarative kiri.toml manifest")
        .executes(|_| Ok(Action::Sync(SyncAction::default())))
        .then(
            Command::arg("args", SyncArgs)
                .help("Optional manifest path and flags (--dry-run, --keep-extra, --upgrade, --offline, --instance)")
                .executes(|ctx| Ok(Action::Sync(ctx.get::<SyncAction>("args").clone()))),
        )
}
