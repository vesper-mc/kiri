use std::{
    collections::BTreeMap,
    fs, io,
    path::{Component, Path, PathBuf},
};

use kiri_fs::UnsafePath;
use kiri_meta::{loader::Loader, side::Side};

use crate::{
    dedicated_server::properties::Properties,
    error::{Error, Result},
    instance::{Instance, InstanceId, QuickPlay, Resolution},
    manifest::{FileSpec, InstanceManifest, LoaderSpec, normalize_relative_path, resolve_relative},
    options::Options,
    paths::Paths,
    server::{self, Server, UpsertOutcome},
};

const LOCAL_SERVER_DEFAULTS: [(&str, &str); 3] = [
    ("server-ip", "127.0.0.1"),
    ("online-mode", "false"),
    ("white-list", "false"),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingChange {
    pub field: &'static str,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstancePlanKind {
    Create,
    Update(Vec<SettingChange>),
    Unchanged,
}

impl InstancePlanKind {
    pub fn has_changes(&self) -> bool {
        !matches!(self, Self::Unchanged)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OptionChange {
    pub key: String,
    pub from: Option<String>,
    pub to: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OptionsSyncPlan {
    pub changes: Vec<OptionChange>,
    pub unchanged: usize,
}

impl OptionsSyncPlan {
    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerUpdate {
    pub name: String,
    pub from: String,
    pub to: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ServersSyncPlan {
    pub added: Vec<Server>,
    pub updated: Vec<ServerUpdate>,
    pub unchanged: usize,
}

impl ServersSyncPlan {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty() && self.updated.is_empty()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ServersSyncOutcome {
    pub added: usize,
    pub updated: usize,
    pub unchanged: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileSyncAction {
    Create,
    Update,
    Unchanged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PlannedFileSource {
    Disk(PathBuf),
    Inline(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlannedFile {
    pub target: String,
    pub source: PlannedFileSource,
    pub action: FileSyncAction,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FilesSyncPlan {
    pub entries: Vec<PlannedFile>,
}

impl FilesSyncPlan {
    pub fn created(&self) -> impl Iterator<Item = &PlannedFile> {
        self.entries
            .iter()
            .filter(|entry| entry.action == FileSyncAction::Create)
    }

    pub fn updated(&self) -> impl Iterator<Item = &PlannedFile> {
        self.entries
            .iter()
            .filter(|entry| entry.action == FileSyncAction::Update)
    }

    pub fn unchanged_count(&self) -> usize {
        self.entries
            .iter()
            .filter(|entry| entry.action == FileSyncAction::Unchanged)
            .count()
    }

    pub fn has_changes(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.action != FileSyncAction::Unchanged)
    }

    /// Checks whether the planned files would create a world directory with `level.dat` (or any file inside `saves/<world>/` for client).
    pub fn creates_world(&self, side: Side, world: &str) -> bool {
        let prefix = match side {
            Side::Client => format!("saves/{world}/"),
            Side::Server => format!("{world}/"),
        };
        let level = format!("{prefix}level.dat");
        self.entries.iter().any(|entry| match side {
            Side::Client => entry.target.starts_with(&prefix),
            Side::Server => entry.target == level,
        })
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FilesSyncOutcome {
    pub created: usize,
    pub updated: usize,
    pub unchanged: usize,
}

pub fn ensure_matching_side(existing: &Instance, declared: &InstanceManifest) -> Result<()> {
    if existing.side != declared.side {
        return Err(Error::ManifestSideMismatch {
            name: existing.name.clone(),
            existing: side_label(existing.side),
            declared: side_label(declared.side),
        });
    }

    Ok(())
}

pub fn plan_instance(
    existing: Option<&Instance>,
    declared: &InstanceManifest,
    resolved_loader: Option<&Loader>,
) -> Result<InstancePlanKind> {
    let Some(existing) = existing else {
        return Ok(InstancePlanKind::Create);
    };
    ensure_matching_side(existing, declared)?;

    let mut changes = Vec::new();
    if existing.description != declared.description {
        changes.push(SettingChange {
            field: "description",
            from: fmt_opt_str(existing.description.as_deref()),
            to: fmt_opt_str(declared.description.as_deref()),
        });
    }
    if existing.version != declared.version {
        changes.push(SettingChange {
            field: "version",
            from: existing.version.clone(),
            to: declared.version.clone(),
        });
    }
    if existing.loader.as_ref() != resolved_loader {
        changes.push(SettingChange {
            field: "loader",
            from: fmt_loader(existing.loader.as_ref()),
            to: fmt_loader(resolved_loader),
        });
    }
    if existing.max_memory_mib != declared.memory {
        changes.push(SettingChange {
            field: "memory",
            from: fmt_memory(existing.max_memory_mib),
            to: fmt_memory(declared.memory),
        });
    }
    if existing.java_path != declared.java {
        changes.push(SettingChange {
            field: "java",
            from: fmt_path(existing.java_path.as_deref()),
            to: fmt_path(declared.java.as_deref()),
        });
    }
    if existing.jvm_args != declared.jvm_args {
        changes.push(SettingChange {
            field: "jvm_args",
            from: fmt_list(&existing.jvm_args),
            to: fmt_list(&declared.jvm_args),
        });
    }
    if existing.resolution != declared.resolution {
        changes.push(SettingChange {
            field: "resolution",
            from: fmt_resolution(existing.resolution),
            to: fmt_resolution(declared.resolution),
        });
    }
    if existing.demo != declared.demo {
        changes.push(SettingChange {
            field: "demo",
            from: fmt_bool(existing.demo),
            to: fmt_bool(declared.demo),
        });
    }
    if existing.quick_play != declared.quick_play {
        changes.push(SettingChange {
            field: "quick_play",
            from: fmt_quick_play(existing.quick_play.as_ref()),
            to: fmt_quick_play(declared.quick_play.as_ref()),
        });
    }
    if existing.quick_play_path != declared.quick_play_path {
        changes.push(SettingChange {
            field: "quick_play_path",
            from: fmt_path(existing.quick_play_path.as_deref()),
            to: fmt_path(declared.quick_play_path.as_deref()),
        });
    }
    if existing.wrapper_command != declared.wrapper {
        changes.push(SettingChange {
            field: "wrapper",
            from: fmt_list(&existing.wrapper_command),
            to: fmt_list(&declared.wrapper),
        });
    }
    if existing.env != declared.env {
        changes.push(SettingChange {
            field: "env",
            from: fmt_env(&existing.env),
            to: fmt_env(&declared.env),
        });
    }

    if changes.is_empty() {
        Ok(InstancePlanKind::Unchanged)
    } else {
        Ok(InstancePlanKind::Update(changes))
    }
}

pub fn new_instance(declared: &InstanceManifest, resolved_loader: Option<Loader>) -> Instance {
    let mut instance = Instance::new(&declared.name, &declared.version);
    instance.side = declared.side;
    apply_settings(&mut instance, declared, resolved_loader);
    instance
}

pub fn apply_settings(
    instance: &mut Instance,
    declared: &InstanceManifest,
    resolved_loader: Option<Loader>,
) {
    instance.description = declared.description.clone();
    instance.version = declared.version.clone();
    instance.loader = resolved_loader;
    instance.max_memory_mib = declared.memory;
    instance.java_path = declared.java.clone();
    instance.jvm_args = declared.jvm_args.clone();
    instance.resolution = declared.resolution;
    instance.demo = declared.demo;
    instance.quick_play = declared.quick_play.clone();
    instance.quick_play_path = declared.quick_play_path.clone();
    instance.wrapper_command = declared.wrapper.clone();
    instance.env = declared.env.clone();
}

pub fn plan_options(
    paths: &Paths,
    existing_id: Option<&InstanceId>,
    side: Side,
    desired: &BTreeMap<String, String>,
) -> Result<OptionsSyncPlan> {
    if desired.is_empty() {
        return Ok(OptionsSyncPlan::default());
    }

    let current: BTreeMap<String, String> = match (existing_id, side) {
        (Some(id), Side::Client) => Options::load(&paths.instance_options(id))?
            .iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
        (Some(id), Side::Server) => Properties::load(&paths.instance_server_properties(id))?
            .iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect(),
        (None, Side::Client) => {
            let defaults = paths.default_options();
            if defaults.is_file() {
                Options::load(&defaults)?
                    .iter()
                    .map(|(k, v)| (k.to_owned(), v.to_owned()))
                    .collect()
            } else {
                BTreeMap::new()
            }
        }
        (None, Side::Server) => LOCAL_SERVER_DEFAULTS
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .collect(),
    };

    let mut plan = OptionsSyncPlan::default();
    for (key, value) in desired {
        match current.get(key) {
            Some(existing) if existing == value => plan.unchanged += 1,
            existing => plan.changes.push(OptionChange {
                key: key.clone(),
                from: existing.cloned(),
                to: value.clone(),
            }),
        }
    }

    Ok(plan)
}

pub fn apply_options(
    paths: &Paths,
    id: &InstanceId,
    side: Side,
    desired: &BTreeMap<String, String>,
) -> Result<usize> {
    if desired.is_empty() {
        return Ok(0);
    }

    match side {
        Side::Client => {
            let file = paths.instance_options(id);
            let mut options = Options::load(&file)?;
            let mut changed = 0;
            for (key, value) in desired {
                let is_same = options
                    .iter()
                    .any(|(existing_k, existing_v)| existing_k == key && existing_v == value);
                if !is_same {
                    options.set(key, value)?;
                    changed += 1;
                }
            }
            if changed > 0 {
                if let Some(parent) = file.parent() {
                    fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
                }
                options.save(&file)?;
            }
            Ok(changed)
        }
        Side::Server => {
            let file = paths.instance_server_properties(id);
            let mut properties = Properties::load(&file)?;
            let mut changed = 0;
            for (key, value) in desired {
                if properties.get(key).as_deref() != Some(value.as_str()) {
                    properties.set(key, value)?;
                    changed += 1;
                }
            }
            if changed > 0 {
                if let Some(parent) = file.parent() {
                    fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
                }
                properties.save(&file)?;
            }
            Ok(changed)
        }
    }
}

pub fn plan_servers(
    paths: &Paths,
    existing_id: Option<&InstanceId>,
    desired: &[Server],
) -> Result<ServersSyncPlan> {
    if desired.is_empty() {
        return Ok(ServersSyncPlan::default());
    }

    let current = match existing_id {
        Some(id) => server::list(&paths.instance_servers(id))?,
        None => Vec::new(),
    };
    let mut plan = ServersSyncPlan::default();
    for wanted in desired {
        match current.iter().find(|entry| entry.name == wanted.name) {
            None => plan.added.push(wanted.clone()),
            Some(existing) if existing.address == wanted.address => plan.unchanged += 1,
            Some(existing) => plan.updated.push(ServerUpdate {
                name: wanted.name.clone(),
                from: existing.address.clone(),
                to: wanted.address.clone(),
            }),
        }
    }

    Ok(plan)
}

pub fn apply_servers(
    paths: &Paths,
    id: &InstanceId,
    desired: &[Server],
) -> Result<ServersSyncOutcome> {
    if desired.is_empty() {
        return Ok(ServersSyncOutcome::default());
    }

    let file = paths.instance_servers(id);
    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
    }

    let mut outcome = ServersSyncOutcome::default();
    for result in server::upsert_many(&file, desired)? {
        match result {
            UpsertOutcome::Added => outcome.added += 1,
            UpsertOutcome::Updated { .. } => outcome.updated += 1,
            UpsertOutcome::Unchanged => outcome.unchanged += 1,
        }
    }

    Ok(outcome)
}

pub fn plan_files(
    base_dir: &Path,
    game_dir: Option<&Path>,
    overrides: Option<&Path>,
    files: &BTreeMap<String, FileSpec>,
) -> Result<FilesSyncPlan> {
    let mut sources: BTreeMap<String, PlannedFileSource> = BTreeMap::new();

    if let Some(overrides_rel) = overrides {
        let overrides_root = resolve_relative(base_dir, overrides_rel);
        if !overrides_root.is_dir() {
            return Err(Error::NotFound {
                what: "overrides directory",
                name: overrides_root.display().to_string(),
            });
        }
        collect_override_sources(&overrides_root, &overrides_root, &mut sources)?;
    }

    for (target, spec) in files {
        let _ = kiri_fs::safe_join(Path::new("."), target)?;
        let normalized = normalize_relative_path(target);
        let planned = match spec {
            FileSpec::Source(rel) => {
                let resolved = resolve_relative(base_dir, rel);
                let metadata = fs::metadata(&resolved).map_err(|source| {
                    if source.kind() == io::ErrorKind::NotFound {
                        Error::NotFound {
                            what: "manifest file",
                            name: resolved.display().to_string(),
                        }
                    } else {
                        Error::io(&resolved, source)
                    }
                })?;
                if !metadata.is_file() {
                    return Err(Error::InvalidManifest {
                        reason: format!(
                            "file source is not a regular file: {}",
                            resolved.display()
                        ),
                    });
                }
                PlannedFileSource::Disk(resolved)
            }
            FileSpec::Content(content) => PlannedFileSource::Inline(content.clone()),
        };
        sources.insert(normalized, planned);
    }

    let mut entries = Vec::with_capacity(sources.len());
    for (target, source) in sources {
        let action = match game_dir {
            None => FileSyncAction::Create,
            Some(game_dir) => {
                let destination = kiri_fs::safe_join(game_dir, &target)?;
                ensure_no_symlink_components(game_dir, &target)?;
                let desired_bytes = read_planned_source(&source)?;
                match fs::read(&destination) {
                    Ok(existing_bytes) if existing_bytes == desired_bytes => {
                        FileSyncAction::Unchanged
                    }
                    Ok(_) => FileSyncAction::Update,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => FileSyncAction::Create,
                    Err(error) => return Err(Error::io(destination, error)),
                }
            }
        };
        entries.push(PlannedFile {
            target,
            source,
            action,
        });
    }

    Ok(FilesSyncPlan { entries })
}

pub fn apply_files(game_dir: &Path, plan: &FilesSyncPlan) -> Result<FilesSyncOutcome> {
    let mut outcome = FilesSyncOutcome::default();
    for entry in &plan.entries {
        if entry.action == FileSyncAction::Unchanged {
            outcome.unchanged += 1;
            continue;
        }

        let destination = kiri_fs::safe_join(game_dir, &entry.target)?;
        ensure_no_symlink_components(game_dir, &entry.target)?;
        let bytes = read_planned_source(&entry.source)?;
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent).map_err(|source| Error::io(parent, source))?;
        }
        kiri_fs::write(&destination, bytes).map_err(|source| Error::io(&destination, source))?;
        match entry.action {
            FileSyncAction::Create => outcome.created += 1,
            FileSyncAction::Update => outcome.updated += 1,
            FileSyncAction::Unchanged => {}
        }
    }

    Ok(outcome)
}

pub fn export_instance(
    paths: &Paths,
    instance: &Instance,
    pinned: bool,
    include_options: bool,
) -> Result<InstanceManifest> {
    let options = if include_options {
        match instance.side {
            Side::Client => Options::load(&paths.instance_options(&instance.id))?
                .iter()
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .collect(),
            Side::Server => Properties::load(&paths.instance_server_properties(&instance.id))?
                .iter()
                .map(|(k, v)| (k.to_owned(), v))
                .collect(),
        }
    } else {
        BTreeMap::new()
    };

    let servers = if instance.side.is_client() {
        server::list(&paths.instance_servers(&instance.id))?
    } else {
        Vec::new()
    };

    Ok(InstanceManifest {
        name: instance.name.clone(),
        description: instance.description.clone(),
        version: instance.version.clone(),
        side: instance.side,
        loader: instance
            .loader
            .as_ref()
            .map(|loader| LoaderSpec::from_loader(loader, pinned)),
        memory: instance.max_memory_mib,
        java: instance.java_path.clone(),
        jvm_args: instance.jvm_args.clone(),
        resolution: instance.resolution,
        demo: instance.demo,
        quick_play: instance.quick_play.clone(),
        quick_play_path: instance.quick_play_path.clone(),
        wrapper: instance.wrapper_command.clone(),
        env: instance.env.clone(),
        mods: BTreeMap::new(),
        plugins: BTreeMap::new(),
        resourcepacks: BTreeMap::new(),
        shaderpacks: BTreeMap::new(),
        datapacks: BTreeMap::new(),
        options,
        servers,
        overrides: None,
        files: BTreeMap::new(),
    })
}

fn collect_override_sources(
    root: &Path,
    dir: &Path,
    out: &mut BTreeMap<String, PlannedFileSource>,
) -> Result<()> {
    let mut entries = fs::read_dir(dir)
        .map_err(|source| Error::io(dir, source))?
        .collect::<io::Result<Vec<_>>>()
        .map_err(|source| Error::io(dir, source))?;
    entries.sort_by_key(fs::DirEntry::file_name);

    for entry in entries {
        let path = entry.path();
        let file_type = entry
            .file_type()
            .map_err(|source| Error::io(&path, source))?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            collect_override_sources(root, &path, out)?;
            continue;
        }
        if !file_type.is_file() {
            continue;
        }

        let relative = path.strip_prefix(root).map_err(|_| UnsafePath {
            path: path.display().to_string(),
        })?;
        let normalized = relative
            .components()
            .filter_map(|component| match component {
                Component::Normal(part) => Some(part.to_string_lossy().into_owned()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("/");
        let _ = kiri_fs::safe_join(Path::new("."), &normalized)?;
        out.insert(normalized, PlannedFileSource::Disk(path));
    }

    Ok(())
}

fn ensure_no_symlink_components(root: &Path, relative: &str) -> Result<()> {
    let components: Vec<_> = Path::new(relative).components().collect();
    let mut current = root.to_path_buf();
    for (index, component) in components.iter().enumerate() {
        current.push(component);
        let is_last = index + 1 == components.len();
        match fs::symlink_metadata(&current) {
            Ok(metadata) => {
                if metadata.file_type().is_symlink() {
                    return Err(UnsafePath {
                        path: relative.to_owned(),
                    }
                    .into());
                }
                if !is_last && !metadata.is_dir() {
                    return Err(Error::io(
                        &current,
                        io::Error::new(
                            io::ErrorKind::AlreadyExists,
                            "parent path is not a directory",
                        ),
                    ));
                }
                if is_last && metadata.is_dir() {
                    return Err(Error::io(
                        &current,
                        io::Error::new(io::ErrorKind::IsADirectory, "target path is a directory"),
                    ));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => break,
            Err(error) => return Err(Error::io(current, error)),
        }
    }

    Ok(())
}

fn read_planned_source(source: &PlannedFileSource) -> Result<Vec<u8>> {
    match source {
        PlannedFileSource::Disk(path) => fs::read(path).map_err(|source| Error::io(path, source)),
        PlannedFileSource::Inline(content) => Ok(content.as_bytes().to_vec()),
    }
}

fn side_label(side: Side) -> &'static str {
    match side {
        Side::Client => "client",
        Side::Server => "server",
    }
}

fn fmt_opt_str(value: Option<&str>) -> String {
    value.unwrap_or("none").to_owned()
}

fn fmt_loader(loader: Option<&Loader>) -> String {
    loader.map_or_else(|| "vanilla".to_owned(), ToString::to_string)
}

fn fmt_memory(mib: Option<u32>) -> String {
    mib.map_or_else(|| "default".to_owned(), |mib| format!("{mib} MiB"))
}

fn fmt_path(path: Option<&Path>) -> String {
    path.map_or_else(|| "default".to_owned(), |p| p.display().to_string())
}

fn fmt_list(items: &[String]) -> String {
    if items.is_empty() {
        "default".to_owned()
    } else {
        items.join(" ")
    }
}

fn fmt_resolution(resolution: Option<Resolution>) -> String {
    resolution.map_or_else(
        || "auto".to_owned(),
        |res| format!("{}x{}", res.width, res.height),
    )
}

fn fmt_bool(value: bool) -> String {
    if value { "on" } else { "off" }.to_owned()
}

fn fmt_quick_play(quick_play: Option<&QuickPlay>) -> String {
    match quick_play {
        Some(QuickPlay::Singleplayer(world)) => format!("singleplayer {world}"),
        Some(QuickPlay::Multiplayer(address)) => format!("multiplayer {address}"),
        Some(QuickPlay::Realms(id)) => format!("realms {id}"),
        None => "default".to_owned(),
    }
}

fn fmt_env(env: &BTreeMap<String, String>) -> String {
    if env.is_empty() {
        "default".to_owned()
    } else {
        env.iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}
