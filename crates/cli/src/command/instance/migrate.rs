use anyhow::Result;
use kiri_app::migrate::{ContentMigration, InstanceMigration, MigratedInstance, MigrationTarget};
use kiri_core::{
    backup::{self, InstanceBackup},
    manifest::LoaderSpec,
    registry::instance::InstanceRegistry,
};
use kiri_meta::loader::{Loader, LoaderKind};
use kiri_mods::migrate::{IncompatibleAction, MigrationOutcome, MigrationPlan};
use serde::Serialize;

use crate::{
    app,
    command::{action::LoaderChoice, listed::loader_name, registry::find},
    context::Context,
    theme::Style,
    ui::json,
};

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

impl From<&MigrationOutcome> for MigrationOutcomeJson {
    fn from(outcome: &MigrationOutcome) -> Self {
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

impl From<InstanceBackup> for MigrationBackupsJson {
    fn from(backup: InstanceBackup) -> Self {
        Self {
            worlds: backup
                .worlds
                .into_iter()
                .map(|world| WorldBackupRefJson {
                    world: world.world,
                    name: world.backup,
                })
                .collect(),
            config: backup.config,
        }
    }
}

impl<'a> ContentMigrationJson<'a> {
    fn new(migration: &'a ContentMigration, outcome: Option<&MigrationOutcome>) -> Self {
        Self {
            kind: migration.place.kind.id(),
            world: migration.place.world.as_deref(),
            incompatible_action: incompatible_action_name(migration.incompatible_action),
            plan: MigrationPlanJson::from(&migration.plan),
            outcome: outcome.map(MigrationOutcomeJson::from),
        }
    }
}

pub struct MigrateArgs {
    pub instance: String,
    pub version: String,
    pub loader: Option<LoaderChoice>,
    pub to: Option<String>,
    pub dry_run: bool,
    pub backup: bool,
    pub remove_incompatible: bool,
}

pub async fn migrate(
    context: &Context,
    registry: InstanceRegistry,
    args: MigrateArgs,
) -> Result<()> {
    let existing = find(&registry, &args.instance)?;
    let loader = match args.loader {
        Some(choice) => choice.into_spec(),
        None => existing
            .loader
            .as_ref()
            .map(|loader| LoaderSpec::unpinned(loader.kind)),
    };
    let target = MigrationTarget {
        version: args.version,
        loader,
        copy_name: args.to,
        remove_incompatible: args.remove_incompatible,
    };
    let status = context.status_output();
    let migration = app::run(context, status, async |app| {
        app.plan_migration(&registry, &existing.name, target).await
    })
    .await?;

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let is_json = context.is_json();
    if !is_json {
        print_migration_report(&migration, &style);
    }

    if args.dry_run {
        if is_json {
            return json::print(&planned_migration_json(&migration));
        }

        println!("{}", style.muted("dry run: no changes made"));
        return Ok(());
    }

    let backup = if args.backup {
        let paths = context.paths().clone();
        let source = migration.source.clone();
        let backup =
            tokio::task::spawn_blocking(move || backup::backup_instance(&paths, &source)).await??;
        if !is_json {
            print_backup(&backup, &style);
        }

        Some(backup)
    } else {
        None
    };
    let migrated = app::run(context, status, async |app| {
        app.apply_migration(registry, &migration).await
    })
    .await?;
    if is_json {
        return json::print(&migrated_json(&migration, &migrated, backup));
    }

    print_migrated(&migration, &migrated, &style);
    Ok(())
}

fn planned_migration_json(
    migration: &InstanceMigration,
) -> MigrationReportJson<'_, TargetLoaderJson<'_>> {
    let InstanceMigration {
        source,
        target,
        content,
    } = migration;
    MigrationReportJson {
        source: &source.name,
        target: target.copy_name.as_deref().unwrap_or(&source.name),
        dry_run: true,
        from: MigrationEndpointJson {
            version: source.version.clone(),
            loader: source.loader.as_ref(),
        },
        to: MigrationEndpointJson {
            version: target.version.clone(),
            loader: target.loader.as_ref().map(|loader| TargetLoaderJson {
                kind: loader.kind,
                version: loader.version.as_deref(),
            }),
        },
        backups: None,
        content: content
            .iter()
            .map(|content| ContentMigrationJson::new(content, None))
            .collect(),
    }
}

fn migrated_json<'a>(
    migration: &'a InstanceMigration,
    migrated: &'a MigratedInstance,
    backup: Option<InstanceBackup>,
) -> MigrationReportJson<'a, &'a Loader> {
    let source = &migration.source;
    let instance = &migrated.instance;
    MigrationReportJson {
        source: &source.name,
        target: &instance.name,
        dry_run: false,
        from: MigrationEndpointJson {
            version: source.version.clone(),
            loader: source.loader.as_ref(),
        },
        to: MigrationEndpointJson {
            version: instance.version.clone(),
            loader: instance.loader.as_ref(),
        },
        backups: backup.map(MigrationBackupsJson::from),
        content: migration
            .content
            .iter()
            .zip(&migrated.outcomes)
            .map(|(content, outcome)| ContentMigrationJson::new(content, Some(outcome)))
            .collect(),
    }
}

fn print_backup(backup: &InstanceBackup, style: &Style) {
    for world in &backup.worlds {
        println!(
            "{} {} {}",
            style.info("backed up world"),
            style.accent(&world.world),
            style.muted(&format!("({})", world.backup)),
        );
    }

    if let Some(name) = &backup.config {
        println!(
            "{} {}",
            style.info("backed up config"),
            style.muted(&format!("({name})")),
        );
    }
}

fn print_migrated(migration: &InstanceMigration, migrated: &MigratedInstance, style: &Style) {
    let instance = &migrated.instance;
    if migration.target.copy_name.is_some() {
        println!(
            "{} {} {} {}",
            style.info("duplicated instance"),
            style.accent(&migration.source.name),
            style.muted("to"),
            style.accent(&instance.name),
        );
    }

    for (content, outcome) in migration.content.iter().zip(&migrated.outcomes) {
        println!(
            "{} {} upgraded, {} unchanged, {} new deps, {} disabled, {} removed, {} kept, {} orphans removed, {} unmanaged",
            style.info(&format!("{}:", content.place.label())),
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

    let loader_summary = instance
        .loader
        .as_ref()
        .map_or_else(String::new, |loader| format!(", {loader}"));
    println!(
        "{} {} {}",
        style.info("migrated instance"),
        style.accent(&instance.name),
        style.muted(&format!("({}{loader_summary})", instance.version)),
    );
}

fn incompatible_action_name(action: IncompatibleAction) -> &'static str {
    match action {
        IncompatibleAction::Disable => "disable",
        IncompatibleAction::Remove => "remove",
        IncompatibleAction::Keep => "keep",
    }
}

fn print_migration_report(migration: &InstanceMigration, style: &Style) {
    let InstanceMigration {
        source,
        target,
        content,
    } = migration;
    let to_loader = target
        .loader
        .as_ref()
        .map_or_else(|| "vanilla".to_owned(), |loader| loader.kind.to_string());
    let destination = match &target.copy_name {
        Some(copy_name) => format!(" -> {copy_name}"),
        None => String::new(),
    };
    println!(
        "{} {}{}: {} ({}) -> {} ({})",
        style.info("migration plan"),
        style.accent(&source.name),
        style.accent(&destination),
        source.version,
        loader_name(source.loader.as_ref()),
        target.version,
        to_loader,
    );
    if content.is_empty() {
        println!("{}", style.muted("no mods or packs to migrate"));
    }

    for content in content {
        println!("{}", style.prompt(&format!("{}:", content.place.label())));
        print_migration_plan(&content.plan, content.incompatible_action, style);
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
