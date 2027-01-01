use std::{
    collections::BTreeMap,
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

use anyhow::Result;
use kiri_command::{Argument, Command, Many, Reader, Suggestion, U32, Word, quote_argv};
use kiri_core::{
    Error as CoreError, backup, dedicated_server,
    game_lock::require_stopped,
    instance::{Instance, QuickPlay, Resolution},
    paths::Paths,
    registry::instance::{self, InstanceRegistry},
    world,
};
use kiri_loader::{fabric, forge, neoforge, paper, quilt};
use kiri_meta::{
    loader::{Loader, LoaderKind},
    side::Side,
};
use kiri_mods::{
    content::ContentKind,
    manager::ModManager,
    migrate::{IncompatibleAction, MigrationOutcome, MigrationPlan},
};
use kiri_registry::PersistedRegistry;
use serde::Serialize;
use tokio::sync::mpsc::unbounded_channel;

use crate::{
    command::{
        Ctx, FilePath, Node,
        action::{
            Action, ContentPlace, EnvEdit, InstanceAction, InstanceAdd, InstanceSetting,
            LoaderChoice, RegistryAction,
        },
        candidates::Candidates,
        content::{content_files, content_places},
        game_versions,
        install::{
            StatusOutput, install, install_loader, require_version, spawn_summary, verify_version,
        },
        instance_names,
        listed::{loader_name, platform_name},
        loader_tag::{fabric_tag, forge_tags, neoforge_tag, paper_tag, quilt_tag},
        migrate_flags::{MigrateFlagsArg, ParsedMigrateFlags},
        open, other_launcher,
        registry::{self, find},
        string,
    },
    context::Context,
    theme::{Style, Theme},
    ui::json::{self, path_string},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceJson {
    pub name: String,
    pub description: Option<String>,
    pub version: String,
    pub side: Side,
    pub loader: Option<Loader>,
    pub game_directory: String,
    pub max_memory_mib: Option<u32>,
    pub java_path: Option<String>,
    pub jvm_args: Vec<String>,
    pub resolution: Option<Resolution>,
    pub demo: bool,
    pub quick_play: Option<QuickPlay>,
    pub quick_play_path: Option<String>,
    pub wrapper_command: Vec<String>,
    pub env: BTreeMap<String, String>,
}

impl InstanceJson {
    pub fn from_instance(instance: &Instance, paths: &Paths) -> Self {
        Self {
            name: instance.name.clone(),
            description: instance.description.clone(),
            version: instance.version.clone(),
            side: instance.side,
            loader: instance.loader.clone(),
            game_directory: path_string(&paths.instance_game_dir(&instance.id)),
            max_memory_mib: instance.max_memory_mib,
            java_path: instance.java_path.as_deref().map(path_string),
            jvm_args: instance.jvm_args.clone(),
            resolution: instance.resolution,
            demo: instance.demo,
            quick_play: instance.quick_play.clone(),
            quick_play_path: instance.quick_play_path.as_deref().map(path_string),
            wrapper_command: instance.wrapper_command.clone(),
            env: instance.env.clone(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ExportJson<'a> {
    instance: &'a str,
    path: String,
    files: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct OpenJson<'a> {
    instance: &'a str,
    path: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TargetLoaderJson<'a> {
    kind: LoaderKind,
    version: Option<&'a str>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MigrationEndpointJson<L> {
    version: String,
    loader: Option<L>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct WorldBackupRefJson {
    world: String,
    name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MigrationBackupsJson {
    worlds: Vec<WorldBackupRefJson>,
    config: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanUpgradeJson<'a> {
    slug: &'a str,
    from_version: &'a str,
    to_version: &'a str,
    preserve_disabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanEntryJson<'a> {
    slug: &'a str,
    version: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanIncompatibleJson<'a> {
    slug: &'a str,
    enabled: bool,
    reason: &'a str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanOrphanJson<'a> {
    slug: &'a str,
    version: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanUnmanagedJson<'a> {
    filename: &'a str,
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MigrationPlanJson<'a> {
    upgrades: Vec<PlanUpgradeJson<'a>>,
    unchanged: Vec<PlanEntryJson<'a>>,
    new_dependencies: Vec<PlanEntryJson<'a>>,
    incompatible: Vec<PlanIncompatibleJson<'a>>,
    orphaned_dependencies: Vec<PlanOrphanJson<'a>>,
    unmanaged: Vec<PlanUnmanagedJson<'a>>,
}

impl<'a> From<&'a MigrationPlan> for MigrationPlanJson<'a> {
    fn from(plan: &'a MigrationPlan) -> Self {
        Self {
            upgrades: plan
                .upgrades
                .iter()
                .map(|upgrade| PlanUpgradeJson {
                    slug: &upgrade.current.slug,
                    from_version: upgrade.current.version(),
                    to_version: upgrade.target.version(),
                    preserve_disabled: upgrade.preserve_disabled,
                })
                .collect(),
            unchanged: plan
                .unchanged
                .iter()
                .map(|entry| PlanEntryJson {
                    slug: &entry.slug,
                    version: entry.version(),
                })
                .collect(),
            new_dependencies: plan
                .new_dependencies
                .iter()
                .map(|entry| PlanEntryJson {
                    slug: &entry.slug,
                    version: entry.version(),
                })
                .collect(),
            incompatible: plan
                .incompatible
                .iter()
                .map(|item| PlanIncompatibleJson {
                    slug: &item.entry.slug,
                    enabled: item.enabled,
                    reason: &item.reason,
                })
                .collect(),
            orphaned_dependencies: plan
                .orphaned_dependencies
                .iter()
                .map(|orphan| PlanOrphanJson {
                    slug: &orphan.entry.slug,
                    version: orphan.entry.version(),
                    enabled: orphan.enabled,
                })
                .collect(),
            unmanaged: plan
                .unmanaged
                .iter()
                .map(|item| PlanUnmanagedJson {
                    filename: &item.filename,
                    enabled: item.enabled,
                })
                .collect(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MigrationOutcomeJson {
    upgraded: usize,
    unchanged: usize,
    new_dependencies: usize,
    disabled: usize,
    removed: usize,
    kept: usize,
    orphaned_removed: usize,
    unmanaged: usize,
}

impl From<MigrationOutcome> for MigrationOutcomeJson {
    fn from(outcome: MigrationOutcome) -> Self {
        Self {
            upgraded: outcome.upgraded,
            unchanged: outcome.unchanged,
            new_dependencies: outcome.new_dependencies,
            disabled: outcome.disabled,
            removed: outcome.removed,
            kept: outcome.kept,
            orphaned_removed: outcome.orphaned_removed,
            unmanaged: outcome.unmanaged,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ContentMigrationJson<'a> {
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    world: Option<&'a str>,
    incompatible_action: &'static str,
    plan: MigrationPlanJson<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    outcome: Option<MigrationOutcomeJson>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MigrationReportJson<'a, L> {
    source: &'a str,
    target: &'a str,
    dry_run: bool,
    from: MigrationEndpointJson<&'a Loader>,
    to: MigrationEndpointJson<L>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backups: Option<MigrationBackupsJson>,
    content: Vec<ContentMigrationJson<'a>>,
}

pub async fn execute(context: &Context, action: InstanceAction) -> Result<()> {
    let mut registry = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    warn_about_unreadable(&registry, &theme);
    match action {
        InstanceAction::Registry(action) => {
            registry::execute(
                &mut registry,
                action,
                true,
                context.is_json(),
                &theme,
                |instance| InstanceJson::from_instance(instance, context.paths()),
                async |registry, arguments| {
                    if context.is_json() {
                        let created =
                            create_instance(context, registry, arguments, StatusOutput::Stderr)
                                .await?;
                        json::print(&InstanceJson::from_instance(&created, context.paths()))
                    } else {
                        add(context, registry, arguments, StatusOutput::Stdout).await
                    }
                },
            )
            .await
        }
        InstanceAction::Edit {
            instance,
            setting: Some(setting),
        } => edit(context, &mut registry, &instance, setting).await,
        InstanceAction::Edit {
            instance,
            setting: None,
        } => {
            let stored = find(&registry, &instance)?;
            if context.is_json() {
                return json::print(&InstanceJson::from_instance(stored, context.paths()));
            }

            let rendered = settings_styled(stored, &theme, io::stdout().is_terminal());
            println!("{rendered}");
            Ok(())
        }
        InstanceAction::Duplicate { source, name } => {
            duplicate(context, registry, &source, &name).await
        }
        InstanceAction::Export { instance, output } => {
            export(context, registry, &instance, output).await
        }
        InstanceAction::Import { file, name } => import(context, registry, &file, name).await,
        InstanceAction::ImportFrom {
            launcher,
            instance,
            name,
        } => other_launcher::import(context, registry, launcher, instance.as_deref(), name).await,
        InstanceAction::Open { instance } => {
            let stored = find(&registry, &instance)?;
            let directory = context.paths().instance_game_dir(&stored.id);
            open::open(&directory)?;
            if context.is_json() {
                json::print(&OpenJson {
                    instance: &stored.name,
                    path: path_string(&directory),
                })
            } else {
                println!("{}", directory.display());
                Ok(())
            }
        }
        InstanceAction::Migrate {
            instance,
            version,
            loader,
            to,
            dry_run,
            backup,
            remove_incompatible,
        } => {
            migrate(
                context,
                registry,
                MigrateArgs {
                    instance,
                    version,
                    loader,
                    to,
                    dry_run,
                    backup,
                    remove_incompatible,
                },
            )
            .await
        }
    }
}

fn warn_about_unreadable(registry: &InstanceRegistry, theme: &Theme) {
    let style = Style::stderr(theme);
    for broken in registry.unreadable() {
        eprintln!(
            "{} {} {}",
            style.warning("cannot read instance"),
            style.accent(broken.id.as_str()),
            style.muted(&format!("({})", broken.error)),
        );
    }
}

pub fn settings(instance: &Instance) -> String {
    settings_styled(instance, &Theme::default(), false)
}

pub fn settings_styled(instance: &Instance, theme: &Theme, colored: bool) -> String {
    let style = theme.style(colored);
    let description = match &instance.description {
        Some(description) => style.text(description),
        None => style.muted("none"),
    };
    let loader = platform_name(instance);
    let loader_styled = if instance.loader.is_some() {
        style.service(&loader)
    } else {
        style.muted(&loader)
    };
    let memory = match instance.max_memory_mib {
        Some(mib) => style.text(&format!("{mib} MiB")),
        None => style.muted("default"),
    };
    let java = match &instance.java_path {
        Some(path) => style.text(&path.display().to_string()),
        None => style.muted("default"),
    };
    let jvm_args = if instance.jvm_args.is_empty() {
        style.muted("default")
    } else {
        style.text(&quote_argv(&instance.jvm_args))
    };
    let resolution = match instance.resolution {
        Some(resolution) => style.text(&format!("{}x{}", resolution.width, resolution.height)),
        None => style.muted("auto"),
    };
    let demo = if instance.demo {
        style.text("on")
    } else {
        style.muted("off")
    };
    let quick_play = match &instance.quick_play {
        Some(QuickPlay::Singleplayer(world)) => style.text(&format!("singleplayer {world}")),
        Some(QuickPlay::Multiplayer(address)) => style.text(&format!("multiplayer {address}")),
        Some(QuickPlay::Realms(id)) => style.text(&format!("realms {id}")),
        None => style.muted("default"),
    };
    let quick_play_path = match &instance.quick_play_path {
        Some(path) => style.text(&path.display().to_string()),
        None => style.muted("default"),
    };
    let wrapper = if instance.wrapper_command.is_empty() {
        style.muted("default")
    } else {
        style.text(&quote_argv(&instance.wrapper_command))
    };
    let env = if instance.env.is_empty() {
        style.muted("default")
    } else {
        let formatted = instance
            .env
            .iter()
            .map(|(key, value)| format!("{key}={}", kiri_command::quote(value)))
            .collect::<Vec<_>>()
            .join(" ");
        style.text(&formatted)
    };
    format!(
        "{}{}\n{}{description}\n{}{}\n{}{loader_styled}\n{}{memory}\n{}{java}\n{}{jvm_args}\n{}{resolution}\n{}{demo}\n{}{quick_play}\n{}{quick_play_path}\n{}{wrapper}\n{}{env}",
        style.prompt("name             "),
        style.accent(&instance.name),
        style.prompt("description      "),
        style.prompt("version          "),
        style.accent(&instance.version),
        style.prompt("loader           "),
        style.prompt("memory           "),
        style.prompt("java             "),
        style.prompt("jvm-args         "),
        style.prompt("resolution       "),
        style.prompt("demo             "),
        style.prompt("quick-play       "),
        style.prompt("quick-play-path  "),
        style.prompt("wrapper          "),
        style.prompt("env              "),
    )
}

/// Installs first so failures leave no instance behind.
pub async fn add(
    context: &Context,
    registry: &mut InstanceRegistry,
    arguments: InstanceAdd,
    status: StatusOutput,
) -> Result<()> {
    let created = create_instance(context, registry, arguments, status).await?;
    let loader_summary = created
        .loader
        .as_ref()
        .map_or_else(String::new, |loader| format!(", {loader}"));
    let theme = context.theme().current();
    let style = status.style(&theme);
    let detail = format!("({}{loader_summary})", created.version);
    let label = match created.side {
        Side::Client => "created instance",
        Side::Server => "created server",
    };
    status.print(&format!(
        "{} {} {}",
        style.info(label),
        style.accent(&created.name),
        style.muted(&detail),
    ));
    if created.side.is_server() {
        status.print(&style.muted(
            "only this computer can join, without a Microsoft account; `options set` changes server-ip, online-mode and white-list",
        ));
    }

    Ok(())
}

async fn create_instance(
    context: &Context,
    registry: &mut InstanceRegistry,
    arguments: InstanceAdd,
    status: StatusOutput,
) -> Result<Instance> {
    let version = require_version(context, arguments.version).await?;
    let vanilla = install(context, &version, arguments.side, status).await?;
    let loader = install_loader(
        context,
        &version,
        arguments.side,
        &arguments.loader,
        Some(&vanilla),
        None,
        status,
    )
    .await?;
    let instance = Instance {
        loader,
        side: arguments.side,
        ..Instance::new(&arguments.name, &version)
    };
    registry.add(instance.clone())?;
    Ok(instance)
}

async fn edit(
    context: &Context,
    registry: &mut InstanceRegistry,
    name: &str,
    setting: InstanceSetting,
) -> Result<()> {
    let existing = find(registry, name)?.clone();
    let java = existing.java_path.as_deref();
    let status = context.status_output();
    match setting {
        InstanceSetting::Name(new_name) => {
            return rename(context, registry, &existing.name, &new_name);
        }
        InstanceSetting::Description(description) => {
            registry.update(&existing.name, |instance| {
                instance.description = description;
            })?;
        }
        InstanceSetting::Version(version) => {
            let vanilla = install(context, &version, existing.side, status).await?;
            let loader = match &existing.loader {
                Some(current) => {
                    let choice = choice_from_kind(current.kind);
                    install_loader(
                        context,
                        &version,
                        existing.side,
                        &choice,
                        Some(&vanilla),
                        java,
                        status,
                    )
                    .await?
                }
                None => None,
            };
            registry.update(&existing.name, |instance| {
                instance.version = version;
                instance.loader = loader;
            })?;
        }
        InstanceSetting::Loader(choice) => {
            if let Some(kind) = choice.kind() {
                dedicated_server::ensure_side_supported(kind, existing.side)?;
            }
            let vanilla = match choice {
                LoaderChoice::Vanilla => None,
                _ => Some(install(context, &existing.version, existing.side, status).await?),
            };
            let loader = install_loader(
                context,
                &existing.version,
                existing.side,
                &choice,
                vanilla.as_ref(),
                java,
                status,
            )
            .await?;
            registry.update(&existing.name, |instance| instance.loader = loader)?;
        }
        InstanceSetting::Memory(memory) => {
            registry.update(&existing.name, |instance| instance.max_memory_mib = memory)?;
        }
        InstanceSetting::Java(path) => {
            registry.update(&existing.name, |instance| instance.java_path = path)?;
        }
        InstanceSetting::JvmArgs(jvm_args) => {
            registry.update(&existing.name, |instance| instance.jvm_args = jvm_args)?;
        }
        InstanceSetting::Resolution(resolution) => {
            registry.update(&existing.name, |instance| instance.resolution = resolution)?;
        }
        InstanceSetting::Demo(demo) => {
            registry.update(&existing.name, |instance| instance.demo = demo)?;
        }
        InstanceSetting::QuickPlay(quick_play) => {
            registry.update(&existing.name, |instance| instance.quick_play = quick_play)?;
        }
        InstanceSetting::QuickPlayPath(quick_play_path) => {
            registry.update(&existing.name, |instance| {
                instance.quick_play_path = quick_play_path;
            })?;
        }
        InstanceSetting::Wrapper(wrapper_command) => {
            registry.update(&existing.name, |instance| {
                instance.wrapper_command = wrapper_command;
            })?;
        }
        InstanceSetting::Env(EnvEdit::Set(entries)) => {
            registry.update(&existing.name, |instance| {
                for (key, value) in entries {
                    instance.env.insert(key, value);
                }
            })?;
        }
        InstanceSetting::Env(EnvEdit::Remove(key)) => {
            registry.update(&existing.name, |instance| {
                instance.env.remove(&key);
            })?;
        }
        InstanceSetting::Env(EnvEdit::Clear) => {
            registry.update(&existing.name, |instance| {
                instance.env.clear();
            })?;
        }
    }

    if context.is_json() {
        let updated = find(registry, &existing.name)?;
        return json::print(&InstanceJson::from_instance(updated, context.paths()));
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {}",
        style.info("updated instance"),
        style.accent(&existing.name)
    );
    Ok(())
}

fn rename(
    context: &Context,
    registry: &mut InstanceRegistry,
    name: &str,
    new_name: &str,
) -> Result<()> {
    registry.rename(name, new_name)?;
    if context.is_json() {
        let renamed = find(registry, new_name)?;
        return json::print(&InstanceJson::from_instance(renamed, context.paths()));
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {} {} {}",
        style.info("renamed instance"),
        style.accent(name),
        style.muted("to"),
        style.accent(new_name),
    );
    Ok(())
}

async fn duplicate(
    context: &Context,
    mut registry: InstanceRegistry,
    source: &str,
    name: &str,
) -> Result<()> {
    let stored_source = find(&registry, source)?.name.clone();
    let target_name = name.to_owned();
    let source_name = stored_source.clone();
    let duplicated =
        tokio::task::spawn_blocking(move || registry.duplicate(&source_name, &target_name))
            .await??;
    if context.is_json() {
        return json::print(&InstanceJson::from_instance(&duplicated, context.paths()));
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {} {} {}",
        style.info("duplicated instance"),
        style.accent(&stored_source),
        style.muted("to"),
        style.accent(&duplicated.name),
    );
    Ok(())
}

async fn export(
    context: &Context,
    registry: InstanceRegistry,
    instance: &str,
    output: Option<PathBuf>,
) -> Result<()> {
    let stored_name = find(&registry, instance)?.name.clone();
    let output = output
        .unwrap_or_else(|| PathBuf::from(format!("{}.zip", kiri_fs::to_file_name(&stored_name))));
    let source_name = stored_name.clone();
    let output_path = output.clone();
    let files =
        tokio::task::spawn_blocking(move || registry.export(&source_name, &output_path)).await??;
    if context.is_json() {
        return json::print(&ExportJson {
            instance: &stored_name,
            path: path_string(&output),
            files,
        });
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let count = format!("({files} files)");
    println!(
        "{} {} {} {} {}",
        style.info("exported instance"),
        style.accent(&stored_name),
        style.muted("to"),
        style.accent(&output.display().to_string()),
        style.muted(&count),
    );
    Ok(())
}

async fn import(
    context: &Context,
    mut registry: InstanceRegistry,
    file: &Path,
    name: Option<String>,
) -> Result<()> {
    let target_name = name.unwrap_or_else(|| default_instance_name(file));
    let archive_path = file.to_path_buf();
    let imported =
        tokio::task::spawn_blocking(move || registry.import(&archive_path, &target_name)).await??;
    if context.is_json() {
        return json::print(&InstanceJson::from_instance(&imported, context.paths()));
    }

    let loader_summary = imported
        .loader
        .as_ref()
        .map_or_else(String::new, |loader| format!(", {loader}"));
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let detail = format!("({}{loader_summary})", imported.version);
    println!(
        "{} {} {}",
        style.info("imported instance"),
        style.accent(&imported.name),
        style.muted(&detail),
    );
    Ok(())
}

fn default_instance_name(path: &Path) -> String {
    path.file_stem()
        .map(|stem| stem.to_string_lossy().trim().to_owned())
        .filter(|name| instance::validate_name(name).is_ok())
        .unwrap_or_else(|| "instance".to_owned())
}

struct MigrateArgs {
    instance: String,
    version: String,
    loader: Option<LoaderChoice>,
    to: Option<String>,
    dry_run: bool,
    backup: bool,
    remove_incompatible: bool,
}

async fn migrate(
    context: &Context,
    mut registry: InstanceRegistry,
    args: MigrateArgs,
) -> Result<()> {
    let existing = find(&registry, &args.instance)?.clone();
    if let Some(target) = &args.to {
        instance::validate_name(target)?;
        if registry.entries().get(target).is_some() {
            return Err(CoreError::AlreadyExists {
                what: "instance",
                name: target.clone(),
            }
            .into());
        }
    }

    let loader_choice = args.loader.clone().unwrap_or_else(|| {
        existing
            .loader
            .as_ref()
            .map_or(LoaderChoice::Vanilla, |loader| {
                choice_from_kind(loader.kind)
            })
    });
    if let Some(kind) = loader_choice.kind() {
        dedicated_server::ensure_side_supported(kind, existing.side)?;
    }
    verify_version(context, &args.version).await?;
    let target_loader_kind = loader_choice.kind();
    let plans = plan_content_migrations(
        context,
        &existing,
        &args.version,
        target_loader_kind,
        args.remove_incompatible,
    )
    .await?;

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let is_json = context.is_json();
    let status = context.status_output();
    if !is_json {
        print_migration_report(&existing, &args, target_loader_kind, &plans, &style);
    }

    if args.dry_run {
        if is_json {
            let target_loader = loader_choice.kind().map(|kind| TargetLoaderJson {
                kind,
                version: requested_loader_version(&loader_choice),
            });
            let report = MigrationReportJson {
                source: &existing.name,
                target: args.to.as_deref().unwrap_or(&existing.name),
                dry_run: true,
                from: MigrationEndpointJson {
                    version: existing.version.clone(),
                    loader: existing.loader.as_ref(),
                },
                to: MigrationEndpointJson {
                    version: args.version.clone(),
                    loader: target_loader,
                },
                backups: None,
                content: plans
                    .iter()
                    .map(|migration| ContentMigrationJson {
                        kind: migration.place.kind.id(),
                        world: migration.place.world.as_deref(),
                        incompatible_action: incompatible_action_name(
                            migration.incompatible_action,
                        ),
                        plan: MigrationPlanJson::from(&migration.plan),
                        outcome: None,
                    })
                    .collect(),
            };
            return json::print(&report);
        }

        println!("{}", style.muted("dry run: no changes made"));
        return Ok(());
    }

    if args.to.is_some() {
        let _ = require_stopped(context.paths(), &existing)?;
    }

    let backups = if args.backup {
        let paths = context.paths().clone();
        let source = existing.clone();
        let (world_backups, config_backup) = tokio::task::spawn_blocking(move || {
            let mut worlds = Vec::new();
            for world in world::list(&paths, &source.id, source.side)? {
                let result = backup::backup_world(&paths, &source, &world.directory, None)?;
                worlds.push((world.name, result.name));
            }

            let config = match backup::backup_config(&paths, &source, None) {
                Ok(result) => Some(result.name),
                Err(CoreError::NotFound {
                    what: "config files",
                    ..
                }) => None,
                Err(error) => return Err(error),
            };
            Ok::<_, CoreError>((worlds, config))
        })
        .await??;

        if !is_json {
            for (world, name) in &world_backups {
                println!(
                    "{} {} {}",
                    style.info("backed up world"),
                    style.accent(world),
                    style.muted(&format!("({name})")),
                );
            }

            if let Some(name) = &config_backup {
                println!(
                    "{} {}",
                    style.info("backed up config"),
                    style.muted(&format!("({name})")),
                );
            }
        }

        Some(MigrationBackupsJson {
            worlds: world_backups
                .into_iter()
                .map(|(world, name)| WorldBackupRefJson { world, name })
                .collect(),
            config: config_backup,
        })
    } else {
        None
    };

    let _stopped = args
        .to
        .is_none()
        .then(|| require_stopped(context.paths(), &existing))
        .transpose()?;

    let vanilla = install(context, &args.version, existing.side, status).await?;
    let installed_loader = install_loader(
        context,
        &args.version,
        existing.side,
        &loader_choice,
        Some(&vanilla),
        existing.java_path.as_deref(),
        status,
    )
    .await?;

    let (mut registry, target) = if let Some(new_name) = args.to {
        let source_name = existing.name.clone();
        let (registry, duplicated) = tokio::task::spawn_blocking(move || {
            let duplicated = registry.duplicate(&source_name, &new_name)?;
            Ok::<_, CoreError>((registry, duplicated))
        })
        .await??;
        if !is_json {
            println!(
                "{} {} {} {}",
                style.info("duplicated instance"),
                style.accent(&existing.name),
                style.muted("to"),
                style.accent(&duplicated.name),
            );
        }
        (registry, duplicated)
    } else {
        (registry, existing.clone())
    };
    let mut outcomes = Vec::with_capacity(plans.len());
    for migration in &plans {
        outcomes.push(apply_content_migration(context, &target, migration, &theme).await?);
    }

    registry.update(&target.name, |instance| {
        instance.version = args.version.clone();
        instance.loader = installed_loader.clone();
    })?;

    if is_json {
        let report = MigrationReportJson {
            source: &existing.name,
            target: &target.name,
            dry_run: false,
            from: MigrationEndpointJson {
                version: existing.version,
                loader: existing.loader.as_ref(),
            },
            to: MigrationEndpointJson {
                version: args.version,
                loader: installed_loader.as_ref(),
            },
            backups,
            content: plans
                .iter()
                .zip(outcomes)
                .map(|(migration, outcome)| ContentMigrationJson {
                    kind: migration.place.kind.id(),
                    world: migration.place.world.as_deref(),
                    incompatible_action: incompatible_action_name(migration.incompatible_action),
                    plan: MigrationPlanJson::from(&migration.plan),
                    outcome: Some(MigrationOutcomeJson::from(outcome)),
                })
                .collect(),
        };
        return json::print(&report);
    }

    let loader_summary = installed_loader
        .as_ref()
        .map_or_else(String::new, |loader| format!(", {loader}"));
    println!(
        "{} {} {}",
        style.info("migrated instance"),
        style.accent(&target.name),
        style.muted(&format!("({}{loader_summary})", args.version)),
    );
    Ok(())
}

fn requested_loader_version(choice: &LoaderChoice) -> Option<&str> {
    match choice {
        LoaderChoice::Vanilla => None,
        LoaderChoice::Fabric(version)
        | LoaderChoice::Forge(version)
        | LoaderChoice::Quilt(version)
        | LoaderChoice::NeoForge(version)
        | LoaderChoice::Paper(version) => version.as_deref(),
    }
}

fn incompatible_action_name(action: IncompatibleAction) -> &'static str {
    match action {
        IncompatibleAction::Disable => "disable",
        IncompatibleAction::Remove => "remove",
        IncompatibleAction::Keep => "keep",
    }
}

struct ContentMigration {
    place: ContentPlace,
    plan: MigrationPlan,
    incompatible_action: IncompatibleAction,
}

impl ContentMigration {
    fn label(&self) -> String {
        match &self.place.world {
            Some(world) => format!("{}s of {world}:", self.place.kind.name()),
            None => format!("{}s:", self.place.kind.name()),
        }
    }
}

async fn plan_content_migrations(
    context: &Context,
    instance: &Instance,
    version: &str,
    loader: Option<LoaderKind>,
    remove_incompatible: bool,
) -> Result<Vec<ContentMigration>> {
    let (events, _receiver) = unbounded_channel();
    let mut migrations = Vec::new();
    for place in content_places(context.paths(), &instance.id, instance.side)? {
        let files = content_files(context.paths(), &instance.id, instance.side, &place)?;
        let plan = ModManager::new(context.client()?, files, &events)
            .plan_migration(version, loader)
            .await?;
        if plan.is_empty() {
            continue;
        }

        let incompatible_action = match place.kind {
            ContentKind::Mod | ContentKind::Plugin if remove_incompatible => {
                IncompatibleAction::Remove
            }
            ContentKind::Mod | ContentKind::Plugin => IncompatibleAction::Disable,
            _ => IncompatibleAction::Keep,
        };
        migrations.push(ContentMigration {
            place,
            plan,
            incompatible_action,
        });
    }

    Ok(migrations)
}

async fn apply_content_migration(
    context: &Context,
    instance: &Instance,
    migration: &ContentMigration,
    theme: &Theme,
) -> Result<MigrationOutcome> {
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let result = ModManager::new(
        context.client()?,
        content_files(
            context.paths(),
            &instance.id,
            instance.side,
            &migration.place,
        )?,
        &events,
    )
    .apply_migration(&migration.plan, migration.incompatible_action)
    .await;
    drop(events);
    let outcome = result?;
    let _ = summary.await?;
    if !context.is_json() {
        let style = Style::stdout(theme);
        println!(
            "{} {} upgraded, {} unchanged, {} new deps, {} disabled, {} removed, {} kept, {} orphans removed, {} unmanaged",
            style.info(&migration.label()),
            outcome.upgraded,
            outcome.unchanged,
            outcome.new_dependencies,
            outcome.disabled,
            outcome.removed,
            outcome.kept,
            outcome.orphaned_removed,
            outcome.unmanaged,
        );
    }
    Ok(outcome)
}

fn print_migration_report(
    existing: &Instance,
    args: &MigrateArgs,
    target_loader: Option<LoaderKind>,
    migrations: &[ContentMigration],
    style: &Style,
) {
    let from_loader = loader_name(existing.loader.as_ref());
    let to_loader = target_loader.map_or_else(|| "vanilla".to_owned(), |kind| kind.to_string());
    let destination = match &args.to {
        Some(target) => format!(" -> {target}"),
        None => String::new(),
    };
    println!(
        "{} {}{}: {} ({}) -> {} ({})",
        style.info("migration plan"),
        style.accent(&existing.name),
        style.accent(&destination),
        existing.version,
        from_loader,
        args.version,
        to_loader,
    );
    if migrations.is_empty() {
        println!("{}", style.muted("no mods or packs to migrate"));
    }

    for migration in migrations {
        println!("{}", style.prompt(&migration.label()));
        print_migration_plan(&migration.plan, migration.incompatible_action, style);
    }
}

fn print_migration_plan(
    plan: &MigrationPlan,
    incompatible_action: IncompatibleAction,
    style: &Style,
) {
    if !plan.upgrades.is_empty() {
        println!("{}", style.info("upgrade:"));
        for upgrade in &plan.upgrades {
            let disabled = if upgrade.preserve_disabled {
                " (stays disabled)"
            } else {
                ""
            };
            println!(
                "  {} {} -> {}{disabled}",
                style.accent(&upgrade.current.slug),
                style.muted(upgrade.current.version()),
                style.text(upgrade.target.version()),
            );
        }
    }

    if !plan.unchanged.is_empty() {
        println!("{}", style.muted("unchanged:"));
        for entry in &plan.unchanged {
            println!(
                "  {} {}",
                style.text(&entry.slug),
                style.muted(entry.version())
            );
        }
    }

    if !plan.new_dependencies.is_empty() {
        println!("{}", style.info("new dependencies:"));
        for dependency in &plan.new_dependencies {
            println!(
                "  {} {}",
                style.accent(&dependency.slug),
                style.muted(dependency.version()),
            );
        }
    }

    if !plan.incompatible.is_empty() {
        let action_label = match incompatible_action {
            IncompatibleAction::Disable => "will disable",
            IncompatibleAction::Remove => "will remove",
            IncompatibleAction::Keep => "will keep as is",
        };
        println!("{} ({action_label}):", style.warning("incompatible"));
        for item in &plan.incompatible {
            let state = if item.enabled {
                ""
            } else {
                " (already disabled)"
            };
            println!(
                "  {} {}{state}",
                style.accent(&item.entry.slug),
                style.muted(&item.reason),
            );
        }
    }

    if !plan.orphaned_dependencies.is_empty() {
        println!("{}", style.warning("orphaned dependencies (will remove):"));
        for orphan in &plan.orphaned_dependencies {
            println!(
                "  {} {}",
                style.accent(&orphan.entry.slug),
                style.muted(orphan.entry.version()),
            );
        }
    }

    if !plan.unmanaged.is_empty() {
        println!("{}", style.muted("unmanaged (left untouched):"));
        for item in &plan.unmanaged {
            let state = if item.enabled { "" } else { " (disabled)" };
            println!("  {}{state}", style.text(&item.filename));
        }
    }
}

fn choice_from_kind(kind: LoaderKind) -> LoaderChoice {
    match kind {
        LoaderKind::Fabric => LoaderChoice::Fabric(None),
        LoaderKind::Forge => LoaderChoice::Forge(None),
        LoaderKind::Quilt => LoaderChoice::Quilt(None),
        LoaderKind::NeoForge => LoaderChoice::NeoForge(None),
        LoaderKind::Paper => LoaderChoice::Paper(None),
    }
}

type MinecraftVersion = fn(Ctx) -> Option<String>;
type Finish = fn(Ctx, LoaderChoice) -> Action;

fn registry_action(action: RegistryAction<InstanceAdd>) -> Action {
    Action::Instance(InstanceAction::Registry(action))
}

pub(crate) fn command() -> Node {
    Command::literal("instance")
        .alias("inst")
        .alias("i")
        .help("Manage instances")
        .executes(|_| Ok(registry_action(RegistryAction::List)))
        .then(registry::list("List the instances", registry_action))
        .then(add_command())
        .then(add_server_command())
        .then(edit_command())
        .then(migrate_command())
        .then(duplicate_command())
        .then(export_command())
        .then(import_command())
        .then(other_launcher::command())
        .then(
            Command::literal("open")
                .help("Open the game directory in the file manager")
                .then(
                    Command::arg("instance", instance_names())
                        .help("Instance name")
                        .executes(|ctx| {
                            Ok(Action::Instance(InstanceAction::Open {
                                instance: string(ctx, "instance"),
                            }))
                        }),
                ),
        )
        .then(registry::remove(
            "instance",
            instance_names(),
            registry_action,
        ))
        .then(registry::clear("Remove every instance", registry_action))
}

struct LoaderVersionArg {
    kind: LoaderKind,
}

impl Argument<Candidates, Action> for LoaderVersionArg {
    type Value = String;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> std::result::Result<Self::Value, Self::Error> {
        let start = reader.cursor();
        let token = reader.read_token().map_err(|error| error.to_string())?;
        if token.starts_with('-') {
            reader.set_cursor(start);
            return Err("expected a loader version".to_owned());
        }

        Ok(token)
    }

    fn suggest(&self, _: &str, ctx: Ctx, out: &mut Vec<Suggestion>) {
        let version = string(ctx, "version");
        let loader_paths = ctx.source.paths.loader();
        match self.kind {
            LoaderKind::Fabric => {
                out.extend(
                    fabric::cached_versions(&loader_paths, &version)
                        .into_iter()
                        .map(|entry| match fabric_tag(&entry) {
                            Some(tag) => Suggestion::described(entry.version, tag),
                            None => Suggestion::new(entry.version),
                        }),
                );
            }
            LoaderKind::Forge => {
                out.extend(
                    forge::cached_versions(&loader_paths, &version)
                        .into_iter()
                        .map(|entry| match forge_tags(&entry) {
                            Some(tags) => Suggestion::described(entry.version, tags),
                            None => Suggestion::new(entry.version),
                        }),
                );
            }
            LoaderKind::Quilt => {
                out.extend(
                    quilt::cached_versions(&loader_paths, &version)
                        .into_iter()
                        .map(|entry| match quilt_tag(&entry) {
                            Some(tag) => Suggestion::described(entry.version, tag),
                            None => Suggestion::new(entry.version),
                        }),
                );
            }
            LoaderKind::NeoForge => {
                out.extend(
                    neoforge::cached_versions(&loader_paths, &version)
                        .into_iter()
                        .map(|entry| match neoforge_tag(&entry) {
                            Some(tag) => Suggestion::described(entry.version, tag),
                            None => Suggestion::new(entry.version),
                        }),
                );
            }
            LoaderKind::Paper => {
                out.extend(
                    paper::cached_versions(&loader_paths, &version)
                        .into_iter()
                        .map(|entry| match paper_tag(&entry) {
                            Some(tag) => Suggestion::described(entry.version, tag),
                            None => Suggestion::new(entry.version),
                        }),
                );
            }
        }
    }

    fn preserve_order(&self) -> bool {
        true
    }
}

fn migrate_action(ctx: Ctx, loader: Option<LoaderChoice>, flags: ParsedMigrateFlags) -> Action {
    Action::Instance(InstanceAction::Migrate {
        instance: string(ctx, "instance"),
        version: string(ctx, "version"),
        loader,
        to: flags.to,
        dry_run: flags.dry_run,
        backup: flags.backup,
        remove_incompatible: flags.remove_incompatible,
    })
}

fn migrate_flags_node(loader: Option<LoaderChoice>) -> Node {
    Command::arg("flags", MigrateFlagsArg)
        .help("Migration flags (--to, --dry-run, --backup, --remove-incompatible)")
        .executes(move |ctx| {
            Ok(migrate_action(
                ctx,
                loader.clone(),
                ctx.get::<ParsedMigrateFlags>("flags").clone(),
            ))
        })
}

fn migrate_loader_node(name: &str, help: &str, kind: LoaderKind) -> Node {
    let default_choice = choice_from_kind(kind);
    let build_choice = move |version: String| match kind {
        LoaderKind::Fabric => LoaderChoice::Fabric(Some(version)),
        LoaderKind::Forge => LoaderChoice::Forge(Some(version)),
        LoaderKind::Quilt => LoaderChoice::Quilt(Some(version)),
        LoaderKind::NeoForge => LoaderChoice::NeoForge(Some(version)),
        LoaderKind::Paper => LoaderChoice::Paper(Some(version)),
    };
    let default_exec = default_choice.clone();
    let default_flags = default_choice;
    Command::literal(name)
        .help(help)
        .executes(move |ctx| {
            Ok(migrate_action(
                ctx,
                Some(default_exec.clone()),
                ParsedMigrateFlags::default(),
            ))
        })
        .then(migrate_flags_node(Some(default_flags)))
        .then(
            Command::arg("loader-version", LoaderVersionArg { kind })
                .help("Mod loader version; omit it for the default")
                .executes(move |ctx| {
                    let choice = build_choice(string(ctx, "loader-version"));
                    Ok(migrate_action(
                        ctx,
                        Some(choice),
                        ParsedMigrateFlags::default(),
                    ))
                })
                .then(
                    Command::arg("flags", MigrateFlagsArg)
                        .help("Migration flags (--to, --dry-run, --backup, --remove-incompatible)")
                        .executes(move |ctx| {
                            let choice = build_choice(string(ctx, "loader-version"));
                            Ok(migrate_action(
                                ctx,
                                Some(choice),
                                ctx.get::<ParsedMigrateFlags>("flags").clone(),
                            ))
                        }),
                ),
        )
}

fn migrate_command() -> Node {
    Command::literal("migrate")
        .alias("mv")
        .help("Migrate an instance to another Minecraft version or loader")
        .then(
            Command::arg("instance", instance_names())
                .help("Instance to migrate")
                .then(
                    Command::arg("version", game_versions())
                        .help("Target Minecraft version")
                        .executes(|ctx| {
                            Ok(migrate_action(ctx, None, ParsedMigrateFlags::default()))
                        })
                        .then(migrate_flags_node(None))
                        .then(
                            Command::literal("vanilla")
                                .help("Remove the mod loader")
                                .executes(|ctx| {
                                    Ok(migrate_action(
                                        ctx,
                                        Some(LoaderChoice::Vanilla),
                                        ParsedMigrateFlags::default(),
                                    ))
                                })
                                .then(migrate_flags_node(Some(LoaderChoice::Vanilla))),
                        )
                        .then(migrate_loader_node(
                            "fabric",
                            "Migrate to Fabric",
                            LoaderKind::Fabric,
                        ))
                        .then(migrate_loader_node(
                            "forge",
                            "Migrate to Forge",
                            LoaderKind::Forge,
                        ))
                        .then(migrate_loader_node(
                            "quilt",
                            "Migrate to Quilt",
                            LoaderKind::Quilt,
                        ))
                        .then(
                            migrate_loader_node(
                                "neoforge",
                                "Migrate to NeoForge",
                                LoaderKind::NeoForge,
                            )
                            .alias("neo"),
                        )
                        .then(migrate_loader_node(
                            "paper",
                            "Migrate to Paper",
                            LoaderKind::Paper,
                        )),
                ),
        )
}

fn duplicate_command() -> Node {
    Command::literal("duplicate")
        .alias("cp")
        .alias("copy")
        .alias("dup")
        .help("Copy an instance, including its settings, mods, and worlds")
        .then(
            Command::arg("source", instance_names())
                .help("Instance to duplicate")
                .then(
                    Command::arg("name", Word::new())
                        .help("Name for the new instance")
                        .executes(|ctx| {
                            Ok(Action::Instance(InstanceAction::Duplicate {
                                source: string(ctx, "source"),
                                name: string(ctx, "name"),
                            }))
                        }),
                ),
        )
}

fn export_command() -> Node {
    Command::literal("export")
        .alias("exp")
        .help("Export an instance to a zip archive")
        .then(
            Command::arg("instance", instance_names())
                .help("Instance to export")
                .executes(|ctx| {
                    Ok(Action::Instance(InstanceAction::Export {
                        instance: string(ctx, "instance"),
                        output: None,
                    }))
                })
                .then(
                    Command::arg("output", FilePath)
                        .help("Optional output zip path")
                        .executes(|ctx| {
                            Ok(Action::Instance(InstanceAction::Export {
                                instance: string(ctx, "instance"),
                                output: Some(PathBuf::from(string(ctx, "output"))),
                            }))
                        }),
                ),
        )
}

fn import_command() -> Node {
    Command::literal("import")
        .alias("imp")
        .help("Import an instance from a zip archive")
        .then(
            Command::arg("file", FilePath)
                .help("Path to the instance zip archive")
                .executes(|ctx| {
                    Ok(Action::Instance(InstanceAction::Import {
                        file: PathBuf::from(string(ctx, "file")),
                        name: None,
                    }))
                })
                .then(
                    Command::arg("name", Word::new())
                        .help("Optional name for the imported instance")
                        .executes(|ctx| {
                            Ok(Action::Instance(InstanceAction::Import {
                                file: PathBuf::from(string(ctx, "file")),
                                name: Some(string(ctx, "name")),
                            }))
                        }),
                ),
        )
}

fn adding(name: String, version: Option<String>, loader: LoaderChoice, side: Side) -> Action {
    registry_action(RegistryAction::Add(InstanceAdd {
        name,
        version,
        loader,
        side,
    }))
}

fn add_command() -> Node {
    let minecraft_version: MinecraftVersion = |ctx| Some(string(ctx, "version"));
    let finish: Finish = |ctx, loader| {
        adding(
            string(ctx, "name"),
            Some(string(ctx, "version")),
            loader,
            Side::Client,
        )
    };
    Command::literal("add")
        .alias("new")
        .alias("create")
        .help("Create an instance")
        .then(
            Command::arg("name", Word::new())
                .help("Name for the new instance")
                .executes(|ctx| {
                    Ok(adding(
                        string(ctx, "name"),
                        None,
                        LoaderChoice::Vanilla,
                        Side::Client,
                    ))
                })
                .then(
                    Command::arg("version", game_versions())
                        .help("Minecraft version; omit it to see the latest ones")
                        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Vanilla)))
                        .then(fabric_node(minecraft_version, finish))
                        .then(forge_node(minecraft_version, finish))
                        .then(quilt_node(minecraft_version, finish))
                        .then(neoforge_node(minecraft_version, finish)),
                ),
        )
}

fn add_server_command() -> Node {
    let minecraft_version: MinecraftVersion = |ctx| Some(string(ctx, "version"));
    let finish: Finish = |ctx, loader| {
        adding(
            string(ctx, "name"),
            Some(string(ctx, "version")),
            loader,
            Side::Server,
        )
    };
    Command::literal("add-server")
        .help("Create a server to run on this computer")
        .then(
            Command::arg("name", Word::new())
                .help("Name for the new server")
                .executes(|ctx| {
                    Ok(adding(
                        string(ctx, "name"),
                        None,
                        LoaderChoice::Vanilla,
                        Side::Server,
                    ))
                })
                .then(
                    Command::arg("version", game_versions())
                        .help("Minecraft version; omit it to see the latest ones")
                        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Vanilla)))
                        .then(fabric_node(minecraft_version, finish))
                        .then(forge_node(minecraft_version, finish))
                        .then(quilt_node(minecraft_version, finish))
                        .then(neoforge_node(minecraft_version, finish))
                        .then(paper_node(minecraft_version, finish)),
                ),
        )
}

fn fabric_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| fabric::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match fabric_tag(&entry) {
                    Some(tag) => Suggestion::described(entry.version, tag),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("fabric")
        .help("Fabric mod loader")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Fabric(None))))
        .then(
            Command::arg("loader-version", versions)
                .help("Fabric loader version; omit it for the latest stable")
                .executes(move |ctx| {
                    Ok(finish(
                        ctx,
                        LoaderChoice::Fabric(Some(string(ctx, "loader-version"))),
                    ))
                }),
        )
}

fn forge_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| forge::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match forge_tags(&entry) {
                    Some(tags) => Suggestion::described(entry.version, tags),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("forge")
        .help("Forge mod loader")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Forge(None))))
        .then(
            Command::arg("loader-version", versions)
                .help("Forge version; omit it for the recommended one")
                .executes(move |ctx| {
                    Ok(finish(
                        ctx,
                        LoaderChoice::Forge(Some(string(ctx, "loader-version"))),
                    ))
                }),
        )
}

fn quilt_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| quilt::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match quilt_tag(&entry) {
                    Some(tag) => Suggestion::described(entry.version, tag),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("quilt")
        .help("Quilt mod loader")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Quilt(None))))
        .then(
            Command::arg("loader-version", versions)
                .help("Quilt loader version; omit it for the latest stable")
                .executes(move |ctx| {
                    Ok(finish(
                        ctx,
                        LoaderChoice::Quilt(Some(string(ctx, "loader-version"))),
                    ))
                }),
        )
}

fn neoforge_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| neoforge::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match neoforge_tag(&entry) {
                    Some(tag) => Suggestion::described(entry.version, tag),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("neoforge")
        .alias("neo")
        .help("NeoForge mod loader")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::NeoForge(None))))
        .then(
            Command::arg("loader-version", versions)
                .help("NeoForge version; omit it for the latest stable")
                .executes(move |ctx| {
                    Ok(finish(
                        ctx,
                        LoaderChoice::NeoForge(Some(string(ctx, "loader-version"))),
                    ))
                }),
        )
}

fn paper_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| paper::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match paper_tag(&entry) {
                    Some(tag) => Suggestion::described(entry.version, tag),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("paper")
        .help("Paper server platform")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Paper(None))))
        .then(
            Command::arg("build", versions)
                .help("Paper build number; omit it for the latest stable")
                .executes(move |ctx| {
                    Ok(finish(ctx, LoaderChoice::Paper(Some(string(ctx, "build")))))
                }),
        )
}

fn editing(ctx: Ctx, setting: Option<InstanceSetting>) -> Action {
    Action::Instance(InstanceAction::Edit {
        instance: string(ctx, "instance"),
        setting,
    })
}

fn set(ctx: Ctx, setting: InstanceSetting) -> Action {
    editing(ctx, Some(setting))
}

fn default_value(setting: InstanceSetting) -> Node {
    Command::literal("default")
        .help("Use the default")
        .executes(move |ctx| Ok(set(ctx, setting.clone())))
}

fn edit_command() -> Node {
    let minecraft_version: MinecraftVersion = |ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .map(|instance| instance.version.clone())
    };
    let finish: Finish = |ctx, loader| set(ctx, InstanceSetting::Loader(loader));
    Command::literal("edit")
        .alias("set")
        .help("Change settings of an instance, keeping its worlds; without a setting, show them")
        .then(
            Command::arg("instance", instance_names())
                .help("Instance to edit")
                .executes(|ctx| Ok(editing(ctx, None)))
                .then(
                    Command::literal("name")
                        .alias("rename")
                        .help("Rename the instance, keeping its worlds and backups")
                        .then(
                            Command::arg("name", Word::new())
                                .help("New name for the instance")
                                .executes(|ctx| {
                                    Ok(set(ctx, InstanceSetting::Name(string(ctx, "name"))))
                                }),
                        ),
                )
                .then(
                    Command::literal("description")
                        .alias("desc")
                        .help("Describe the instance")
                        .then(
                            Command::literal("default")
                                .help("Remove the description")
                                .executes(|ctx| Ok(set(ctx, InstanceSetting::Description(None)))),
                        )
                        .then(
                            Command::arg("text", Many::new(Word::new()))
                                .help("What the instance is for")
                                .executes(|ctx| {
                                    let text = ctx.get::<Vec<String>>("text").join(" ");
                                    Ok(set(ctx, InstanceSetting::Description(Some(text))))
                                }),
                        ),
                )
                .then(
                    Command::literal("version")
                        .alias("ver")
                        .help("Change the Minecraft version")
                        .then(
                            Command::arg("version", game_versions())
                                .help("Minecraft version")
                                .executes(|ctx| {
                                    Ok(set(ctx, InstanceSetting::Version(string(ctx, "version"))))
                                }),
                        ),
                )
                .then(
                    Command::literal("loader")
                        .help("Switch the mod loader")
                        .then(
                            Command::literal("vanilla")
                                .help("Remove the mod loader")
                                .executes(|ctx| {
                                    Ok(set(ctx, InstanceSetting::Loader(LoaderChoice::Vanilla)))
                                }),
                        )
                        .then(fabric_node(minecraft_version, finish))
                        .then(forge_node(minecraft_version, finish))
                        .then(quilt_node(minecraft_version, finish))
                        .then(neoforge_node(minecraft_version, finish))
                        .then(paper_node(minecraft_version, finish)),
                )
                .then(
                    Command::literal("memory")
                        .alias("mem")
                        .alias("ram")
                        .help("Maximum heap size")
                        .then(default_value(InstanceSetting::Memory(None)))
                        .then(
                            Command::arg("mib", U32)
                                .help("Maximum heap size in MiB")
                                .executes(|ctx| {
                                    Ok(set(
                                        ctx,
                                        InstanceSetting::Memory(Some(*ctx.get::<u32>("mib"))),
                                    ))
                                }),
                        ),
                )
                .then(
                    Command::literal("java")
                        .help("Java executable to use instead of the Mojang runtime")
                        .then(default_value(InstanceSetting::Java(None)))
                        .then(
                            Command::arg("path", crate::command::java::JavaPath)
                                .help("Path of the Java executable")
                                .executes(|ctx| {
                                    Ok(set(
                                        ctx,
                                        InstanceSetting::Java(Some(PathBuf::from(string(
                                            ctx, "path",
                                        )))),
                                    ))
                                }),
                        ),
                )
                .then(
                    Command::literal("jvm-args")
                        .alias("jvm")
                        .help("Extra JVM arguments")
                        .then(default_value(InstanceSetting::JvmArgs(Vec::new())))
                        .then(
                            Command::arg("args", Many::new(Word::new()))
                                .help("Extra JVM arguments; they replace the current ones")
                                .executes(|ctx| {
                                    Ok(set(
                                        ctx,
                                        InstanceSetting::JvmArgs(
                                            ctx.get::<Vec<String>>("args").clone(),
                                        ),
                                    ))
                                }),
                        ),
                )
                .then(
                    Command::literal("resolution")
                        .alias("res")
                        .help("Window size (width height, auto, or default)")
                        .then(default_value(InstanceSetting::Resolution(None)))
                        .then(
                            Command::literal("auto")
                                .help("Use Minecraft's default window size")
                                .executes(|ctx| Ok(set(ctx, InstanceSetting::Resolution(None)))),
                        )
                        .then(
                            Command::arg("width", U32).help("Window width").then(
                                Command::arg("height", U32)
                                    .help("Window height")
                                    .executes(|ctx| {
                                        let width = *ctx.get::<u32>("width");
                                        let height = *ctx.get::<u32>("height");
                                        if width == 0 || height == 0 {
                                            return Err(
                                                "resolution dimensions must be greater than zero"
                                                    .to_owned(),
                                            );
                                        }
                                        Ok(set(
                                            ctx,
                                            InstanceSetting::Resolution(Some(Resolution {
                                                width,
                                                height,
                                            })),
                                        ))
                                    }),
                            ),
                        ),
                )
                .then(
                    Command::literal("demo")
                        .help("Launch in demo mode")
                        .then(default_value(InstanceSetting::Demo(false)))
                        .then(
                            Command::literal("on")
                                .help("Enable demo mode")
                                .executes(|ctx| Ok(set(ctx, InstanceSetting::Demo(true)))),
                        )
                        .then(
                            Command::literal("off")
                                .help("Disable demo mode")
                                .executes(|ctx| Ok(set(ctx, InstanceSetting::Demo(false)))),
                        ),
                )
                .then(
                    Command::literal("quick-play")
                        .alias("qp")
                        .help("Load straight into a world, server, or Realm")
                        .then(default_value(InstanceSetting::QuickPlay(None)))
                        .then(
                            Command::literal("singleplayer")
                                .help("Open a singleplayer world")
                                .then(
                                    Command::arg("world", Word::new())
                                        .help("World folder name")
                                        .executes(|ctx| {
                                            Ok(set(
                                                ctx,
                                                InstanceSetting::QuickPlay(Some(
                                                    QuickPlay::Singleplayer(string(ctx, "world")),
                                                )),
                                            ))
                                        }),
                                ),
                        )
                        .then(
                            Command::literal("multiplayer")
                                .help("Connect to a multiplayer server")
                                .then(
                                    Command::arg("address", Word::new())
                                        .help("Server host or host:port")
                                        .executes(|ctx| {
                                            Ok(set(
                                                ctx,
                                                InstanceSetting::QuickPlay(Some(
                                                    QuickPlay::Multiplayer(string(ctx, "address")),
                                                )),
                                            ))
                                        }),
                                ),
                        )
                        .then(
                            Command::literal("realms").help("Join a Realm by ID").then(
                                Command::arg("id", Word::new())
                                    .help("Realm ID")
                                    .executes(|ctx| {
                                        Ok(set(
                                            ctx,
                                            InstanceSetting::QuickPlay(Some(QuickPlay::Realms(
                                                string(ctx, "id"),
                                            ))),
                                        ))
                                    }),
                            ),
                        ),
                )
                .then(
                    Command::literal("quick-play-path")
                        .help("Path for the Quick Play history JSON")
                        .then(default_value(InstanceSetting::QuickPlayPath(None)))
                        .then(
                            Command::arg("path", FilePath)
                                .help("Output JSON file path")
                                .executes(|ctx| {
                                    Ok(set(
                                        ctx,
                                        InstanceSetting::QuickPlayPath(Some(PathBuf::from(
                                            string(ctx, "path"),
                                        ))),
                                    ))
                                }),
                        ),
                )
                .then(
                    Command::literal("wrapper")
                        .help("Wrapper command run before Java (e.g. gamemoderun)")
                        .then(default_value(InstanceSetting::Wrapper(Vec::new())))
                        .then(
                            Command::arg("command", Many::new(Word::new()))
                                .help("Wrapper executable and its arguments; replaces the current one")
                                .executes(|ctx| {
                                    let args = ctx.get::<Vec<String>>("command").clone();
                                    if args.first().is_some_and(|first| first.trim().is_empty()) {
                                        return Err("wrapper command cannot be empty".to_owned());
                                    }
                                    Ok(set(ctx, InstanceSetting::Wrapper(args)))
                                }),
                        ),
                )
                .then(env_node()),
        )
}

fn env_node() -> Node {
    let env_keys = Word::new().suggests(|ctx: Ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .map(|instance| instance.env.keys().cloned().map(Suggestion::new).collect())
            .unwrap_or_default()
    });
    Command::literal("env")
        .help("Environment variables for the game process")
        .then(default_value(InstanceSetting::Env(EnvEdit::Clear)))
        .then(
            Command::literal("unset")
                .alias("rm")
                .help("Remove an environment variable")
                .then(
                    Command::arg("key", env_keys)
                        .help("Environment variable name")
                        .executes(|ctx| {
                            Ok(set(
                                ctx,
                                InstanceSetting::Env(EnvEdit::Remove(string(ctx, "key"))),
                            ))
                        }),
                ),
        )
        .then(
            Command::arg("vars", Many::new(Word::new()))
                .help("KEY=VALUE entries to set (merges with existing)")
                .executes(|ctx| {
                    let entries = ctx
                        .get::<Vec<String>>("vars")
                        .iter()
                        .map(|raw| parse_env_entry(raw))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(set(ctx, InstanceSetting::Env(EnvEdit::Set(entries))))
                }),
        )
}

pub(crate) fn parse_env_entry(raw: &str) -> std::result::Result<(String, String), String> {
    let Some((key, value)) = raw.split_once('=') else {
        return Err(format!(
            "invalid environment variable '{raw}': expected KEY=VALUE"
        ));
    };
    if key.is_empty() {
        return Err(format!(
            "invalid environment variable '{raw}': name cannot be empty"
        ));
    }
    if key.contains('\0') || value.contains('\0') {
        return Err("environment variable cannot contain NUL".to_owned());
    }
    Ok((key.to_owned(), value.to_owned()))
}
