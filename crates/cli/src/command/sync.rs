use std::path::{Path, PathBuf};

use anyhow::Result;
use kiri_app::sync::{InstanceSync, SyncRequest};
use kiri_command::{Argument, Command, Reader, Suggestion};
use kiri_core::{
    manifest::{
        Manifest,
        reconcile::{FileSyncAction, InstancePlanKind, SettingChange},
        resolve_manifest_path,
    },
    registry::instance::InstanceRegistry,
};
use kiri_meta::{loader::Loader, side::Side};
use serde::Serialize;

use crate::{
    app,
    command::{
        Ctx, Node,
        action::{Action, SyncAction},
        candidates::Candidates,
        path_complete,
    },
    context::Context,
    theme::Style,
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
    let request = SyncRequest {
        base_dir: &loaded.base_dir,
        declared: &selected,
        upgrade: action.upgrade,
        keep_extra: action.keep_extra,
        offline: action.offline,
    };
    let plans = app::run(context, context.status_output(), async |app| {
        let app = match &endpoints.modrinth_url {
            Some(url) => app.with_modrinth_url(url),
            None => app,
        };
        if action.dry_run {
            app.preview_sync(&registry, &request).await
        } else {
            app.sync(&mut registry, &request).await
        }
    })
    .await?;

    if context.is_json() {
        return print_json_report(&loaded.path, action.dry_run, &plans);
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    for plan in &plans {
        print_instance_report(plan, action.dry_run, &style);
    }

    if action.dry_run {
        println!("{}", style.muted("dry run: no changes made"));
    }

    Ok(())
}

fn action_label(planned: &InstanceSync) -> &'static str {
    match planned.instance_plan {
        InstancePlanKind::Create => "created",
        InstancePlanKind::Update(_) => "updated",
        InstancePlanKind::Unchanged if planned.has_changes() => "updated",
        InstancePlanKind::Unchanged => "unchanged",
    }
}

fn print_instance_report(planned: &InstanceSync, dry_run: bool, style: &Style) {
    let loader_summary = planned
        .loader
        .as_ref()
        .map_or_else(|| "vanilla".to_owned(), ToString::to_string);
    let side = if planned.declared.side.is_server() {
        ", server"
    } else {
        ""
    };
    let header_verb = match (dry_run, action_label(planned)) {
        (true, "created") => style.info("would create instance"),
        (true, "updated") => style.info("would update instance"),
        (true, _) => style.muted("up to date"),
        (false, "created") => style.info("created instance"),
        (false, "updated") => style.info("synced instance"),
        (false, _) => style.muted("up to date"),
    };
    println!(
        "{header_verb} {} {}",
        style.accent(&planned.declared.name),
        style.muted(&format!(
            "({}, {loader_summary}{side})",
            planned.declared.version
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

        println!("  {}", style.prompt(&format!("{}:", content.place.label())));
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

fn print_json_report(path: &Path, dry_run: bool, plans: &[InstanceSync]) -> Result<()> {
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
                name: &planned.declared.name,
                side: planned.declared.side,
                action: action_label(planned),
                version: &planned.declared.version,
                loader: planned.loader.as_ref(),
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
