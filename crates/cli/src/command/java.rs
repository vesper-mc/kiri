use std::{
    collections::BTreeSet,
    io::{self, IsTerminal, Write},
};

use anyhow::{Result, anyhow, bail};
use kiri_command::{Argument, Command, Reader, Suggestion, UnterminatedQuote};
use kiri_core::{
    Error as CoreError, game_lock,
    install::runtime::{self, AvailableRuntime, RuntimeInstaller},
    java::{
        self, CheckStatus, JavaCheck, JavaInventory, JavaRequirement, ManagedRuntime,
        RemovedRuntime, ResolutionSource, SystemJava,
    },
    launch::java::{self as launch_java, JavaSource},
    registry::instance::InstanceRegistry,
    time::StopWatch,
};
use kiri_meta::rules::Environment;
use kiri_registry::PersistedRegistry;
use serde::Serialize;
use tokio::{sync::mpsc::unbounded_channel, task::JoinSet};

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, JavaAction},
        candidates::Candidates,
        confirm::confirm,
        install::spawn_summary,
        instance_argument, path_complete, print_listing,
        registry::{find, yes_flag},
        string,
    },
    context::Context,
    shell::suggestion,
    theme::{Style, Theme},
    ui::{
        format::{self, file_size},
        json::{self, path_string},
    },
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ManagedRuntimeJson<'a> {
    component: &'a str,
    version: Option<&'a str>,
    major_version: Option<u32>,
    vendor: Option<&'a str>,
    executable: Option<String>,
    size: u64,
    healthy: bool,
    in_use_by: &'a [String],
}

impl<'a> From<&'a ManagedRuntime> for ManagedRuntimeJson<'a> {
    fn from(runtime: &'a ManagedRuntime) -> Self {
        Self {
            component: &runtime.component,
            version: runtime.version.as_deref(),
            major_version: runtime.major_version,
            vendor: runtime.vendor.as_deref(),
            executable: runtime.executable.as_deref().map(path_string),
            size: runtime.size,
            healthy: runtime.healthy,
            in_use_by: &runtime.in_use_by,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SystemJavaJson<'a> {
    executable: String,
    version: &'a str,
    major_version: u32,
    vendor: Option<&'a str>,
    source: JavaSource,
}

impl<'a> From<&'a SystemJava> for SystemJavaJson<'a> {
    fn from(java: &'a SystemJava) -> Self {
        Self {
            executable: path_string(&java.executable),
            version: &java.version,
            major_version: java.major_version,
            vendor: java.vendor.as_deref(),
            source: java.source,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JavaListJson<'a> {
    managed: Vec<ManagedRuntimeJson<'a>>,
    system: Vec<SystemJavaJson<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AvailableRuntimeJson<'a> {
    component: &'a str,
    version: Option<&'a str>,
    major_version: Option<u32>,
    released: Option<&'a str>,
    installed: bool,
}

impl<'a> From<&'a AvailableRuntime> for AvailableRuntimeJson<'a> {
    fn from(runtime: &'a AvailableRuntime) -> Self {
        Self {
            component: &runtime.component,
            version: runtime.version.as_deref(),
            major_version: runtime.major_version,
            released: runtime.released.as_deref(),
            installed: runtime.installed,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InstalledRuntimeJson<'a> {
    component: &'a str,
    version: Option<String>,
    major_version: Option<u32>,
    vendor: Option<String>,
    executable: String,
    downloaded_files: usize,
    skipped_files: usize,
    downloaded_bytes: u64,
}

#[derive(Serialize)]
struct RemovedRuntimeJson<'a> {
    removed: &'a str,
    size: u64,
}

#[derive(Serialize)]
struct PrunedRuntimeItemJson<'a> {
    component: &'a str,
    size: u64,
}

#[derive(Serialize)]
struct PruneJson<'a> {
    removed: Vec<PrunedRuntimeItemJson<'a>>,
    size: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RequirementJson<'a> {
    component: &'a str,
    major_version: u32,
}

#[derive(Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
enum ResolutionSourceJson<'a> {
    Override,
    Managed { component: &'a str },
    System { origin: JavaSource },
    NotInstalled { component: &'a str },
    Missing,
    UnknownVersion,
}

impl<'a> From<&'a ResolutionSource> for ResolutionSourceJson<'a> {
    fn from(source: &'a ResolutionSource) -> Self {
        match source {
            ResolutionSource::InstanceOverride => Self::Override,
            ResolutionSource::Managed { component } => Self::Managed { component },
            ResolutionSource::System { source } => Self::System { origin: *source },
            ResolutionSource::NotInstalled { component } => Self::NotInstalled { component },
            ResolutionSource::Missing => Self::Missing,
            ResolutionSource::UnknownVersion => Self::UnknownVersion,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct JavaCheckJson<'a> {
    instance: &'a str,
    version: &'a str,
    required: Option<RequirementJson<'a>>,
    source: ResolutionSourceJson<'a>,
    executable: Option<String>,
    detected_version: Option<&'a str>,
    detected_major_version: Option<u32>,
    vendor: Option<&'a str>,
    status: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    offline_fallback: Option<SystemJavaJson<'a>>,
}

impl<'a> From<&'a JavaCheck> for JavaCheckJson<'a> {
    fn from(check: &'a JavaCheck) -> Self {
        Self {
            instance: &check.instance,
            version: &check.version,
            required: check.required.as_ref().map(|req| RequirementJson {
                component: &req.component,
                major_version: req.major_version,
            }),
            source: ResolutionSourceJson::from(&check.source),
            executable: check.executable.as_deref().map(path_string),
            detected_version: check.detected_version.as_deref(),
            detected_major_version: check.detected_major_version,
            vendor: check.vendor.as_deref(),
            status: status_label(check.status),
            note: check.note.as_deref(),
            offline_fallback: check.offline_fallback.as_ref().map(SystemJavaJson::from),
        }
    }
}

pub(crate) struct JavaPath;

impl Argument<Candidates, Action> for JavaPath {
    type Value = String;
    type Error = UnterminatedQuote;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<String, Self::Error> {
        reader.read_token()
    }

    fn suggest(&self, typed: &str, ctx: Ctx, out: &mut Vec<Suggestion>) {
        out.extend(
            ctx.source
                .java_paths
                .iter()
                .map(|entry| Suggestion::described(&entry.path, &entry.description)),
        );
        out.extend(path_complete::suggest_paths(typed));
    }

    fn preserve_order(&self) -> bool {
        true
    }
}

pub async fn execute(context: &Context, action: JavaAction) -> Result<()> {
    match action {
        JavaAction::List => list(context).await,
        JavaAction::Available => available(context).await,
        JavaAction::Install { target } => install(context, &target).await,
        JavaAction::Remove { component, yes } => remove(context, &component, yes).await,
        JavaAction::Prune { yes } => prune(context, yes).await,
        JavaAction::Check { instance } => check(context, instance).await,
    }
}

async fn list(context: &Context) -> Result<()> {
    let inventory = java::list(context.paths()).await?;
    if context.is_json() {
        return json::print(&JavaListJson {
            managed: inventory
                .managed
                .iter()
                .map(ManagedRuntimeJson::from)
                .collect(),
            system: inventory.system.iter().map(SystemJavaJson::from).collect(),
        });
    }

    let theme = context.theme().current();
    let colored = io::stdout().is_terminal();
    print_inventory(&inventory, &theme, colored)
}

fn print_inventory(inventory: &JavaInventory, theme: &Theme, colored: bool) -> Result<()> {
    let style = theme.style(colored);
    if inventory.managed.is_empty() && inventory.system.is_empty() {
        println!("{}", style.muted("no Java runtimes found"));
        return Ok(());
    }

    let mut out = io::stdout().lock();
    if !inventory.managed.is_empty() {
        writeln!(out, "{}", style.prompt("Managed runtimes:"))?;
        let rows: Vec<Vec<String>> = inventory
            .managed
            .iter()
            .map(|entry| {
                let version = if entry.healthy {
                    entry.version.clone().unwrap_or_else(|| "-".to_owned())
                } else {
                    "broken".to_owned()
                };
                let usage = if entry.in_use_by.is_empty() {
                    "unused".to_owned()
                } else {
                    format!("used by {}", entry.in_use_by.join(", "))
                };
                let executable = entry
                    .executable
                    .as_deref()
                    .map_or_else(|| "missing".to_owned(), |path| path.display().to_string());
                vec![
                    entry.component.clone(),
                    version,
                    file_size(entry.size),
                    usage,
                    executable,
                ]
            })
            .collect();
        out.write_all(format::table(&rows, theme, colored).as_bytes())?;
    }

    if !inventory.managed.is_empty() && !inventory.system.is_empty() {
        writeln!(out)?;
    }

    if !inventory.system.is_empty() {
        writeln!(out, "{}", style.prompt("System Javas:"))?;
        let rows: Vec<Vec<String>> = inventory
            .system
            .iter()
            .map(|entry| {
                vec![
                    entry.version.clone(),
                    entry.vendor.clone().unwrap_or_else(|| "-".to_owned()),
                    java_source_label(entry.source).to_owned(),
                    entry.executable.display().to_string(),
                ]
            })
            .collect();
        out.write_all(format::table(&rows, theme, colored).as_bytes())?;
    }

    Ok(out.flush()?)
}

async fn available(context: &Context) -> Result<()> {
    let environment = Environment::host();
    let (events, _receiver) = unbounded_channel();
    let runtimes = RuntimeInstaller::new(context.client()?, context.paths(), &events)
        .with_environment(environment)
        .available()
        .await?;
    if context.is_json() {
        let items: Vec<AvailableRuntimeJson<'_>> =
            runtimes.iter().map(AvailableRuntimeJson::from).collect();
        return json::print(&items);
    }

    let rows: Vec<Vec<String>> = runtimes
        .into_iter()
        .map(|entry| {
            let status = if entry.installed {
                "installed"
            } else {
                "available"
            };
            vec![
                entry.component,
                entry.version.unwrap_or_else(|| "-".to_owned()),
                status.to_owned(),
            ]
        })
        .collect();
    let empty = format!(
        "no Mojang Java runtimes available for {} {}",
        environment.os, environment.arch
    );
    print_listing(&rows, &empty, &context.theme().current())?;
    Ok(())
}

async fn install(context: &Context, target: &str) -> Result<()> {
    let stopwatch = StopWatch::new();
    let environment = Environment::host();
    let client = context.client()?;
    let paths = context.paths();
    let index = runtime::fetch_index(client, paths).await?;
    let component = runtime::resolve_component(&index, &environment, target).map_err(|error| {
        if matches!(error, CoreError::RuntimeUnavailable { .. }) {
            let available = runtime::available_in(&index, paths, &environment).unwrap_or_default();
            if !available.is_empty() {
                let similar = suggestion::similar(&available, target, |entry| &entry.component);
                let shown: Vec<&str> = if similar.is_empty() {
                    available
                        .iter()
                        .map(|entry| entry.component.as_str())
                        .collect()
                } else {
                    similar
                        .into_iter()
                        .map(|entry| entry.component.as_str())
                        .collect()
                };
                let label = if shown.len() == available.len() {
                    "available runtimes"
                } else {
                    "similar runtimes"
                };
                return anyhow!("{error}\n{label}: {}", shown.join(", "));
            }
        }

        error.into()
    })?;

    let theme = context.theme().current();
    let (events, receiver) = unbounded_channel();
    let summary = spawn_summary(receiver, theme.clone());
    let installed = RuntimeInstaller::new(client, paths, &events)
        .with_environment(environment)
        .install(&component)
        .await;
    drop(events);
    let executable = installed?;
    let summary = summary.await?;
    let probed = launch_java::probe(&executable).await;

    let status = context.status_output();
    let style = status.style(&theme);
    let version_suffix = probed
        .as_ref()
        .map(|java| format!(" ({})", java.version))
        .unwrap_or_default();
    let stats = format!(
        " in {:.1} s: {} files downloaded ({:.1} MiB), {} up to date",
        stopwatch.elapsed().as_secs_f64(),
        summary.downloaded_files,
        summary.downloaded_mib(),
        summary.skipped_files,
    );
    status.print(&format!(
        "{} {}{}{}",
        style.info("installed"),
        style.accent(&component),
        style.muted(&version_suffix),
        style.muted(&stats),
    ));

    if context.is_json() {
        return json::print(&InstalledRuntimeJson {
            component: &component,
            version: probed.as_ref().map(|java| java.version.clone()),
            major_version: probed.as_ref().map(|java| java.major_version),
            vendor: probed.and_then(|java| java.vendor),
            executable: path_string(&executable),
            downloaded_files: summary.downloaded_files,
            skipped_files: summary.skipped_files,
            downloaded_bytes: summary.downloaded_bytes,
        });
    }

    Ok(())
}

async fn remove(context: &Context, component: &str, yes: bool) -> Result<()> {
    kiri_fs::safe_segment(component)?;
    let paths = context.paths();
    if !paths.runtime(component).is_dir() {
        let error = CoreError::NotFound {
            what: "Java runtime",
            name: component.to_owned(),
        };
        let installed = runtime::installed_components(paths).unwrap_or_default();
        if installed.is_empty() {
            return Err(error.into());
        }

        let similar = suggestion::similar(&installed, component, String::as_str);
        if similar.is_empty() {
            return Err(anyhow!(
                "{error}\ninstalled runtimes: {}",
                installed.join(", ")
            ));
        }

        let names: Vec<&str> = similar.into_iter().map(String::as_str).collect();
        return Err(anyhow!("{error}\nsimilar runtimes: {}", names.join(", ")));
    }

    if game_lock::is_runtime_in_use(paths, component)? {
        return Err(CoreError::RuntimeInUse {
            component: component.to_owned(),
        }
        .into());
    }

    let theme = context.theme().current();
    if !yes {
        let usage = java::runtime_usage(paths)?;
        let question = match usage.get(component) {
            Some(instances) if !instances.is_empty() => format!(
                "Remove Java runtime {component} (used by {})? It will be re-downloaded on launch.",
                instances.join(", ")
            ),
            _ => format!("Remove Java runtime {component}?"),
        };
        if !confirm(&question, &theme)? {
            bail!("not removed");
        }
    }

    let paths = paths.clone();
    let target = component.to_owned();
    let removed = tokio::task::spawn_blocking(move || java::remove(&paths, &target)).await??;
    if context.is_json() {
        return json::print(&RemovedRuntimeJson {
            removed: &removed.component,
            size: removed.size,
        });
    }

    let style = Style::stdout(&theme);
    println!(
        "{} {} {}",
        style.warning("removed Java runtime"),
        style.accent(&removed.component),
        style.muted(&format!("({})", file_size(removed.size))),
    );
    Ok(())
}

async fn prune(context: &Context, yes: bool) -> Result<()> {
    let paths = context.paths().clone();
    let unused = tokio::task::spawn_blocking(move || java::unused_runtimes(&paths)).await??;
    let theme = context.theme().current();
    if unused.is_empty() {
        if context.is_json() {
            return json::print(&PruneJson {
                removed: Vec::new(),
                size: 0,
            });
        }

        let style = Style::stdout(&theme);
        println!("{}", style.muted("no unused Java runtimes"));
        return Ok(());
    }

    let total_size: u64 = unused.iter().map(|entry| entry.size).sum();
    let names: Vec<&str> = unused
        .iter()
        .map(|entry| entry.component.as_str())
        .collect();
    if !yes {
        let question = format!(
            "Remove {} unused Java runtime(s) ({}, {})?",
            unused.len(),
            names.join(", "),
            file_size(total_size),
        );
        if !confirm(&question, &theme)? {
            bail!("nothing removed");
        }
    }

    let paths = context.paths().clone();
    let removed: Vec<RemovedRuntime> = tokio::task::spawn_blocking(move || {
        let mut outcomes = Vec::new();
        for entry in unused {
            match java::remove(&paths, &entry.component) {
                Ok(outcome) => outcomes.push(outcome),
                Err(CoreError::RuntimeInUse { .. } | CoreError::NotFound { .. }) => {}
                Err(error) => return Err(error),
            }
        }

        kiri_core::Result::Ok(outcomes)
    })
    .await??;

    let removed_size: u64 = removed.iter().map(|entry| entry.size).sum();
    if context.is_json() {
        let items: Vec<PrunedRuntimeItemJson<'_>> = removed
            .iter()
            .map(|entry| PrunedRuntimeItemJson {
                component: &entry.component,
                size: entry.size,
            })
            .collect();
        return json::print(&PruneJson {
            removed: items,
            size: removed_size,
        });
    }

    let style = Style::stdout(&theme);
    let removed_names: Vec<&str> = removed
        .iter()
        .map(|entry| entry.component.as_str())
        .collect();
    if removed_names.is_empty() {
        println!("{}", style.muted("no unused Java runtimes"));
    } else {
        println!(
            "{} {} {}",
            style.info(&format!(
                "removed {} unused Java runtime(s)",
                removed_names.len()
            )),
            style.muted(&format!("({})", file_size(removed_size))),
            style.accent(&removed_names.join(", ")),
        );
    }

    Ok(())
}

async fn check(context: &Context, instance: Option<String>) -> Result<()> {
    let paths = context.paths();
    let instances = InstanceRegistry::load(paths)?;
    let theme = context.theme().current();
    if let Some(name) = instance {
        let stored = find(&instances, &name)?;
        let report = java::check_instance(paths, stored).await?;
        if context.is_json() {
            return json::print(&JavaCheckJson::from(&report));
        }

        print_check_detail(&report, &theme);
        return Ok(());
    }

    let mut checks: JoinSet<kiri_core::Result<(usize, JavaCheck)>> = JoinSet::new();
    for (index, stored) in instances.entries().iter().cloned().enumerate() {
        let paths = paths.clone();
        checks.spawn(async move {
            let report = java::check_instance(&paths, &stored).await?;
            kiri_core::Result::Ok((index, report))
        });
    }

    let mut results = Vec::new();
    while let Some(joined) = checks.join_next().await {
        results.push(joined??);
    }

    results.sort_unstable_by_key(|(index, _)| *index);
    let reports: Vec<JavaCheck> = results.into_iter().map(|(_, report)| report).collect();

    if context.is_json() {
        let items: Vec<JavaCheckJson<'_>> = reports.iter().map(JavaCheckJson::from).collect();
        return json::print(&items);
    }

    let rows: Vec<Vec<String>> = reports
        .iter()
        .map(|report| {
            let required = report.required.as_ref().map_or_else(
                || "-".to_owned(),
                |req| format!("Java {} ({})", req.major_version, req.component),
            );
            let version = report
                .detected_version
                .clone()
                .unwrap_or_else(|| "-".to_owned());
            vec![
                report.instance.clone(),
                required,
                source_label(&report.source),
                version,
                status_label(report.status).to_owned(),
            ]
        })
        .collect();
    print_listing(&rows, "no instances", &theme)?;
    Ok(())
}

fn print_check_detail(report: &JavaCheck, theme: &Theme) {
    let style = Style::stdout(theme);
    let required = report
        .required
        .as_ref()
        .map_or_else(|| "unknown".to_owned(), format_requirement);
    let resolved = source_label(&report.source);
    let executable = report
        .executable
        .as_deref()
        .map_or_else(|| "none".to_owned(), |path| path.display().to_string());
    let version = match (&report.detected_version, &report.vendor) {
        (Some(version), Some(vendor)) => format!("{version} ({vendor})"),
        (Some(version), None) => version.clone(),
        (None, _) => "none".to_owned(),
    };
    let status = status_label(report.status);
    let status_styled = match report.status {
        CheckStatus::Ok => style.info(status),
        CheckStatus::NotInstalled | CheckStatus::Mismatch => style.warning(status),
        CheckStatus::Broken | CheckStatus::Missing => style.error(status),
    };

    let mut rows = vec![
        ("instance", style.accent(&report.instance)),
        ("minecraft", style.text(&report.version)),
        ("required", style.text(&required)),
        ("resolved", style.text(&resolved)),
        ("executable", style.text(&executable)),
        ("version", style.text(&version)),
        ("status", status_styled),
    ];
    if let Some(fallback) = &report.offline_fallback {
        let vendor = fallback
            .vendor
            .as_deref()
            .map(|vendor| format!(", {vendor}"))
            .unwrap_or_default();
        rows.push((
            "offline fallback",
            style.muted(&format!(
                "{} (Java {}{vendor})",
                fallback.executable.display(),
                fallback.major_version
            )),
        ));
    }

    if let Some(note) = &report.note {
        rows.push(("note", style.muted(note)));
    }

    let width = rows.iter().map(|(label, _)| label.len()).max().unwrap_or(0);
    for (label, value) in rows {
        println!("{}  {value}", style.prompt(&format!("{label:<width$}")));
    }
}

fn format_requirement(requirement: &JavaRequirement) -> String {
    format!(
        "Java {} ({})",
        requirement.major_version, requirement.component
    )
}

fn java_source_label(source: JavaSource) -> &'static str {
    match source {
        JavaSource::JavaHome => "JAVA_HOME",
        JavaSource::Path => "PATH",
        JavaSource::System => "system",
    }
}

fn source_label(source: &ResolutionSource) -> String {
    match source {
        ResolutionSource::InstanceOverride => "override".to_owned(),
        ResolutionSource::Managed { component } => format!("managed ({component})"),
        ResolutionSource::System { source } => java_source_label(*source).to_owned(),
        ResolutionSource::NotInstalled { component } => format!("managed ({component})"),
        ResolutionSource::Missing => "missing".to_owned(),
        ResolutionSource::UnknownVersion => "unknown".to_owned(),
    }
}

fn status_label(status: CheckStatus) -> &'static str {
    match status {
        CheckStatus::Ok => "ok",
        CheckStatus::NotInstalled => "not installed",
        CheckStatus::Mismatch => "mismatch",
        CheckStatus::Broken => "broken",
        CheckStatus::Missing => "missing",
    }
}

fn installed_runtime_names() -> Words {
    Words::new().suggests(|ctx| {
        ctx.source
            .installed_runtimes
            .iter()
            .map(Suggestion::new)
            .collect()
    })
}

fn install_targets() -> Words {
    Words::new()
        .suggests(|ctx| {
            let mut items = Vec::new();
            let mut majors = BTreeSet::new();
            for entry in &ctx.source.available_runtimes {
                let description = match &entry.version {
                    Some(version) => format!("Java {version}"),
                    None => "Mojang runtime".to_owned(),
                };
                items.push(Suggestion::described(&entry.component, description));
                if let Some(major) = entry.major_version {
                    majors.insert(major);
                }
            }

            for major in majors.into_iter().rev() {
                items.push(Suggestion::described(
                    major.to_string(),
                    format!("Latest Mojang Java {major}"),
                ));
            }

            items
        })
        .preserve_order()
}

pub(crate) fn command() -> Node {
    let removing = |ctx: Ctx, yes| {
        Action::Java(JavaAction::Remove {
            component: string(ctx, "component"),
            yes,
        })
    };
    Command::literal("java")
        .alias("runtime")
        .alias("runtimes")
        .help("Manage Java runtimes")
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List installed Mojang runtimes and detected system Javas")
                .executes(|_| Ok(Action::Java(JavaAction::List))),
        )
        .then(
            Command::literal("available")
                .alias("avail")
                .help("List Mojang Java runtimes available for this platform")
                .executes(|_| Ok(Action::Java(JavaAction::Available))),
        )
        .then(
            Command::literal("install")
                .alias("i")
                .help("Download or repair a Mojang Java runtime (component or major version)")
                .then(
                    Command::arg("runtime", install_targets())
                        .help("Runtime component name or Java major version")
                        .executes(|ctx| {
                            Ok(Action::Java(JavaAction::Install {
                                target: string(ctx, "runtime"),
                            }))
                        }),
                ),
        )
        .then(
            Command::literal("remove")
                .alias("rm")
                .alias("del")
                .alias("uninstall")
                .help("Remove an installed Mojang Java runtime")
                .then(
                    Command::arg("component", installed_runtime_names())
                        .help("Installed runtime component name")
                        .executes(move |ctx| Ok(removing(ctx, false)))
                        .then(yes_flag(move |ctx| removing(ctx, true))),
                ),
        )
        .then(
            Command::literal("prune")
                .help("Remove installed Mojang Java runtimes not used by any instance")
                .executes(|_| Ok(Action::Java(JavaAction::Prune { yes: false })))
                .then(yes_flag(|_| Action::Java(JavaAction::Prune { yes: true }))),
        )
        .then(
            Command::literal("check")
                .help("Show which Java an instance will use and verify it works")
                .executes(|_| Ok(Action::Java(JavaAction::Check { instance: None })))
                .then(instance_argument().executes(|ctx| {
                    Ok(Action::Java(JavaAction::Check {
                        instance: Some(string(ctx, "instance")),
                    }))
                })),
        )
}
