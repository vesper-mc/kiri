use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Result, bail};
use kiri_app::content::{ContentPlace, content_files};
use kiri_command::{Argument, Command, Reader, Suggestion};
use kiri_core::{
    Error as CoreError,
    instance::Instance,
    manifest::{
        ContentSource, ContentSpec, DEFAULT_MANIFEST_FILE, FileSpec, InstanceManifest, LoaderSpec,
        Manifest, ManifestLayout, reconcile::export_instance, resolve_manifest_path,
        resolve_relative,
    },
    paths::Paths,
    registry::instance::InstanceRegistry,
    world,
};
use kiri_meta::{loader::LoaderKind, side::Side};
use kiri_mods::{content::ContentKind, manager::list_mods};
use kiri_registry::PersistedRegistry;
use serde::Serialize;

use crate::{
    command::{
        Ctx, FilePath, Node,
        action::{Action, ManifestAction},
        candidates::Candidates,
        instance_argument, path_complete,
        registry::find,
        string,
    },
    context::Context,
    theme::Style,
    ui::json::{self, path_string},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct LoaderSpecJson<'a> {
    kind: LoaderKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    version: Option<&'a str>,
}

impl<'a> From<&'a LoaderSpec> for LoaderSpecJson<'a> {
    fn from(spec: &'a LoaderSpec) -> Self {
        Self {
            kind: spec.kind,
            version: spec.version.as_deref(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct CheckedInstanceJson<'a> {
    name: &'a str,
    version: &'a str,
    side: Side,
    loader: Option<LoaderSpecJson<'a>>,
    mods: usize,
    plugins: usize,
    resourcepacks: usize,
    shaderpacks: usize,
    datapacks: usize,
    options: usize,
    servers: usize,
    files: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ManifestCheckJson<'a> {
    path: String,
    layout: &'static str,
    valid: bool,
    instances: Vec<CheckedInstanceJson<'a>>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SkippedExportItem {
    instance: String,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    world: Option<String>,
    name: String,
    reason: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ManifestExportJson {
    path: String,
    layout: &'static str,
    instances: Vec<String>,
    skipped: Vec<SkippedExportItem>,
}

pub fn execute(context: &Context, action: ManifestAction) -> Result<()> {
    match action {
        ManifestAction::Check { path } => check(context, path.as_deref()),
        ManifestAction::Export {
            instance,
            all,
            output,
            unpinned,
            include_options,
        } => export(
            context,
            instance.as_deref(),
            all,
            output,
            unpinned,
            include_options,
        ),
    }
}

fn check(context: &Context, path: Option<&Path>) -> Result<()> {
    let manifest_path = resolve_manifest_path(path);
    let loaded = Manifest::load(&manifest_path)?;
    for instance in &loaded.manifest.instances {
        verify_referenced_paths(&loaded.base_dir, instance)?;
    }

    if context.is_json() {
        let instances = loaded
            .manifest
            .instances
            .iter()
            .map(|inst| CheckedInstanceJson {
                name: &inst.name,
                version: &inst.version,
                side: inst.side,
                loader: inst.loader.as_ref().map(LoaderSpecJson::from),
                mods: inst.mods.len(),
                plugins: inst.plugins.len(),
                resourcepacks: inst.resourcepacks.len(),
                shaderpacks: inst.shaderpacks.len(),
                datapacks: inst.datapacks.values().map(BTreeMap::len).sum(),
                options: inst.options.len(),
                servers: inst.servers.len(),
                files: inst.files.len(),
            })
            .collect();
        return json::print(&ManifestCheckJson {
            path: path_string(&loaded.path),
            layout: layout_label(loaded.manifest.layout),
            valid: true,
            instances,
        });
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {} {}",
        style.info("valid manifest"),
        style.accent(&loaded.path.display().to_string()),
        style.muted(&format!(
            "({} instance{})",
            loaded.manifest.instances.len(),
            if loaded.manifest.instances.len() == 1 {
                ""
            } else {
                "s"
            }
        )),
    );
    for inst in &loaded.manifest.instances {
        let loader = inst
            .loader
            .as_ref()
            .map_or_else(|| "vanilla".to_owned(), ToString::to_string);
        let side = if inst.side.is_server() { " server" } else { "" };
        println!(
            "  {} {}",
            style.accent(&inst.name),
            style.muted(&format!("({}, {loader}{side})", inst.version)),
        );
    }

    Ok(())
}

fn verify_referenced_paths(base_dir: &Path, instance: &InstanceManifest) -> Result<()> {
    if let Some(overrides) = &instance.overrides {
        let resolved = resolve_relative(base_dir, overrides);
        if !resolved.is_dir() {
            return Err(CoreError::NotFound {
                what: "overrides directory",
                name: resolved.display().to_string(),
            }
            .into());
        }
    }

    for spec in instance.files.values() {
        if let FileSpec::Source(path) = spec {
            require_regular_file(base_dir, path, "manifest file")?;
        }
    }

    let maps = [
        &instance.mods,
        &instance.plugins,
        &instance.resourcepacks,
        &instance.shaderpacks,
    ];
    for map in maps {
        for spec in map.values() {
            if let ContentSource::File(path) = &spec.source {
                require_regular_file(base_dir, path, "local content file")?;
            }
        }
    }

    for map in instance.datapacks.values() {
        for spec in map.values() {
            if let ContentSource::File(path) = &spec.source {
                require_regular_file(base_dir, path, "local content file")?;
            }
        }
    }

    Ok(())
}

fn require_regular_file(base_dir: &Path, rel: &Path, what: &'static str) -> Result<()> {
    let resolved = resolve_relative(base_dir, rel);
    match fs::metadata(&resolved) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => bail!("{what} is not a regular file: {}", resolved.display()),
        Err(source) if source.kind() == std::io::ErrorKind::NotFound => Err(CoreError::NotFound {
            what,
            name: resolved.display().to_string(),
        }
        .into()),
        Err(source) => Err(CoreError::io(resolved, source).into()),
    }
}

fn export(
    context: &Context,
    instance_name: Option<&str>,
    all: bool,
    output: Option<PathBuf>,
    unpinned: bool,
    include_options: bool,
) -> Result<()> {
    let registry = InstanceRegistry::load(context.paths())?;
    let output_path = output.unwrap_or_else(|| PathBuf::from(DEFAULT_MANIFEST_FILE));
    let pinned = !unpinned;
    let mut skipped = Vec::new();

    let manifest = if all {
        let mut stored: Vec<&Instance> = registry.entries().iter().collect();
        if stored.is_empty() {
            bail!("no instances to export");
        }

        stored.sort_by(|left, right| left.name.cmp(&right.name));
        let mut exported = Vec::with_capacity(stored.len());
        for instance in stored {
            exported.push(build_exported_instance(
                context.paths(),
                instance,
                pinned,
                include_options,
                &mut skipped,
            )?);
        }

        Manifest::multi(exported)
    } else {
        let name = instance_name.ok_or_else(|| anyhow::anyhow!("missing instance name"))?;
        let stored = find(&registry, name)?;
        let exported = build_exported_instance(
            context.paths(),
            stored,
            pinned,
            include_options,
            &mut skipped,
        )?;
        Manifest::single(exported)
    };

    manifest.save(&output_path)?;

    let instance_names: Vec<String> = manifest
        .instances
        .iter()
        .map(|inst| inst.name.clone())
        .collect();
    if context.is_json() {
        return json::print(&ManifestExportJson {
            path: path_string(&output_path),
            layout: layout_label(manifest.layout),
            instances: instance_names,
            skipped,
        });
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let summary = if all {
        format!(
            "{} instance{}",
            instance_names.len(),
            if instance_names.len() == 1 { "" } else { "s" }
        )
    } else {
        instance_names[0].clone()
    };
    println!(
        "{} {} {} {}",
        style.info("exported manifest for"),
        style.accent(&summary),
        style.muted("to"),
        style.accent(&output_path.display().to_string()),
    );
    for item in &skipped {
        let world_suffix = item
            .world
            .as_deref()
            .map_or_else(String::new, |world| format!(" ({world})"));
        println!(
            "  {} {} {}{} {}",
            style.warning("skipped"),
            style.muted(item.kind),
            style.accent(&item.name),
            style.muted(&world_suffix),
            style.muted(&format!("({})", item.reason)),
        );
    }

    Ok(())
}

fn build_exported_instance(
    paths: &Paths,
    instance: &Instance,
    pinned: bool,
    include_options: bool,
    skipped: &mut Vec<SkippedExportItem>,
) -> Result<InstanceManifest> {
    let mut manifest = export_instance(paths, instance, pinned, include_options)?;

    let loader_kind = instance.loader.as_ref().map(|loader| loader.kind);
    if loader_kind.is_some_and(|kind| !kind.is_plugin_loader()) {
        manifest.mods = export_content(
            paths,
            instance,
            &ContentPlace {
                kind: ContentKind::Mod,
                world: None,
            },
            pinned,
            skipped,
        )?;
    }

    if loader_kind.is_some_and(LoaderKind::is_plugin_loader) {
        manifest.plugins = export_content(
            paths,
            instance,
            &ContentPlace {
                kind: ContentKind::Plugin,
                world: None,
            },
            pinned,
            skipped,
        )?;
    }

    if instance.side.is_client() {
        manifest.resourcepacks = export_content(
            paths,
            instance,
            &ContentPlace {
                kind: ContentKind::ResourcePack,
                world: None,
            },
            pinned,
            skipped,
        )?;
        manifest.shaderpacks = export_content(
            paths,
            instance,
            &ContentPlace {
                kind: ContentKind::ShaderPack,
                world: None,
            },
            pinned,
            skipped,
        )?;
    }

    for world_entry in world::list(paths, &instance.id, instance.side)? {
        let place = ContentPlace {
            kind: ContentKind::DataPack,
            world: Some(world_entry.directory.clone()),
        };
        let exported = export_content(paths, instance, &place, pinned, skipped)?;
        if !exported.is_empty() {
            manifest.datapacks.insert(world_entry.directory, exported);
        }
    }

    Ok(manifest)
}

fn export_content(
    paths: &Paths,
    instance: &Instance,
    place: &ContentPlace,
    pinned: bool,
    skipped: &mut Vec<SkippedExportItem>,
) -> Result<BTreeMap<String, ContentSpec>> {
    let files = content_files(paths, &instance.id, instance.side, place)?;
    let listed = list_mods(&files)?;
    let mut entries = BTreeMap::new();

    for item in listed.managed {
        if item.entry.dependency {
            continue;
        }

        match &item.entry.modrinth {
            Some(source) => {
                let version = pinned.then(|| source.version_number.clone());
                entries.insert(
                    item.entry.slug,
                    ContentSpec::modrinth(version, item.enabled),
                );
            }
            None => {
                skipped.push(SkippedExportItem {
                    instance: instance.name.clone(),
                    kind: place.kind.id(),
                    world: place.world.clone(),
                    name: item.entry.filename,
                    reason: "local file",
                });
            }
        }
    }

    for item in listed.unmanaged {
        skipped.push(SkippedExportItem {
            instance: instance.name.clone(),
            kind: place.kind.id(),
            world: place.world.clone(),
            name: item.filename,
            reason: "unmanaged file",
        });
    }

    Ok(entries)
}

fn layout_label(layout: ManifestLayout) -> &'static str {
    match layout {
        ManifestLayout::Single => "single",
        ManifestLayout::Multi => "multi",
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct ExportTail {
    output: Option<PathBuf>,
    unpinned: bool,
    include_options: bool,
}

struct ExportTailArg;

const EXPORT_FLAGS: [(&str, &str); 2] = [
    (
        "--unpinned",
        "Export unpinned loader and mod versions (*) instead of exact versions",
    ),
    (
        "--include-options",
        "Include options.txt or server.properties entries in [options]",
    ),
];

impl Argument<Candidates, Action> for ExportTailArg {
    type Value = ExportTail;
    type Error = String;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> std::result::Result<Self::Value, Self::Error> {
        let mut parsed = ExportTail::default();
        while {
            reader.skip_whitespace();
            !reader.is_at_end()
        } {
            let token = reader.read_token().map_err(|error| error.to_string())?;
            match token.as_str() {
                "--unpinned" => {
                    if parsed.unpinned {
                        return Err("duplicate flag --unpinned".to_owned());
                    }

                    parsed.unpinned = true;
                }
                "--include-options" => {
                    if parsed.include_options {
                        return Err("duplicate flag --include-options".to_owned());
                    }

                    parsed.include_options = true;
                }
                other if other.starts_with('-') => {
                    return Err(format!("unknown export flag: {other}"));
                }
                other => {
                    if parsed.output.is_some() {
                        return Err(format!(
                            "unexpected argument '{other}': only one output path is allowed"
                        ));
                    }

                    if other.trim().is_empty() {
                        return Err("output path cannot be empty".to_owned());
                    }

                    parsed.output = Some(PathBuf::from(other));
                }
            }
        }

        Ok(parsed)
    }

    fn suggest(&self, typed: &str, _: Ctx, out: &mut Vec<Suggestion>) {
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

        let mut unpinned = false;
        let mut include_options = false;
        let mut has_output = false;
        for (token, _) in complete {
            match token.as_str() {
                "--unpinned" => unpinned = true,
                "--include-options" => include_options = true,
                other if !other.starts_with('-') => has_output = true,
                _ => {}
            }
        }

        for (flag, description) in EXPORT_FLAGS {
            let allowed = match flag {
                "--unpinned" => !unpinned,
                "--include-options" => !include_options,
                _ => false,
            };
            if allowed {
                out.push(Suggestion::described(flag, description));
            }
        }

        if !has_output && !current.starts_with('-') {
            out.extend(path_complete::suggest_paths(current));
        }
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

pub(crate) fn command() -> Node {
    Command::literal("manifest")
        .help("Validate or export declarative kiri.toml manifests (apply with `sync`)")
        .then(
            Command::literal("check")
                .alias("validate")
                .help("Validate a kiri.toml manifest without making changes")
                .executes(|_| Ok(Action::Manifest(ManifestAction::Check { path: None })))
                .then(
                    Command::arg("path", FilePath)
                        .help("Manifest file or directory (defaults to kiri.toml)")
                        .executes(|ctx| {
                            Ok(Action::Manifest(ManifestAction::Check {
                                path: Some(PathBuf::from(string(ctx, "path"))),
                            }))
                        }),
                ),
        )
        .then(
            Command::literal("export")
                .alias("exp")
                .help("Export an instance (or --all) to a kiri.toml manifest")
                .then(
                    Command::literal("--all")
                        .help("Export every instance into a multi-instance manifest")
                        .executes(|_| {
                            Ok(Action::Manifest(ManifestAction::Export {
                                instance: None,
                                all: true,
                                output: None,
                                unpinned: false,
                                include_options: false,
                            }))
                        })
                        .then(
                            Command::arg("options", ExportTailArg)
                                .help("Optional output path and flags (--unpinned, --include-options)")
                                .executes(|ctx| {
                                    let tail = ctx.get::<ExportTail>("options");
                                    Ok(Action::Manifest(ManifestAction::Export {
                                        instance: None,
                                        all: true,
                                        output: tail.output.clone(),
                                        unpinned: tail.unpinned,
                                        include_options: tail.include_options,
                                    }))
                                }),
                        ),
                )
                .then(
                    instance_argument()
                        .executes(|ctx| {
                            Ok(Action::Manifest(ManifestAction::Export {
                                instance: Some(string(ctx, "instance")),
                                all: false,
                                output: None,
                                unpinned: false,
                                include_options: false,
                            }))
                        })
                        .then(
                            Command::arg("options", ExportTailArg)
                                .help("Optional output path and flags (--unpinned, --include-options)")
                                .executes(|ctx| {
                                    let tail = ctx.get::<ExportTail>("options");
                                    Ok(Action::Manifest(ManifestAction::Export {
                                        instance: Some(string(ctx, "instance")),
                                        all: false,
                                        output: tail.output.clone(),
                                        unpinned: tail.unpinned,
                                        include_options: tail.include_options,
                                    }))
                                }),
                        ),
                ),
        )
}
