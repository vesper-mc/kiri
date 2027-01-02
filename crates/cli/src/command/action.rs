use std::path::PathBuf;

use kiri_app::content::ContentPlace;
use kiri_command::HelpPage;
use kiri_core::{
    game_file::GameFileKind,
    instance::{QuickPlay, Resolution},
    manifest::LoaderSpec,
    other_launcher::OtherLauncher,
};
use kiri_meta::{loader::LoaderKind, manifest::VersionKind, side::Side};

use crate::command::launch_flags::LaunchFlags;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Versions(KindFilter),
    Loaders {
        kind: LoaderKindArg,
        version: Option<String>,
    },
    Run {
        version: Option<String>,
        flags: LaunchFlags,
    },
    Launch {
        instance: String,
        flags: LaunchFlags,
    },
    Ps {
        instance: Option<String>,
    },
    Stop(StopAction),
    LogTail(LogTailAction),
    Instance(InstanceAction),
    Backup(BackupAction),
    Content(ContentPlace, ContentAction),
    World(WorldAction),
    Client(ClientAction),
    Java(JavaAction),
    Clean,
    Server(ServerAction),
    Options(OptionsAction),
    ConfigFile(ConfigFileAction),
    GameFile(GameFileKind, GameFileAction),
    Modpack(ModpackAction),
    Sync(SyncAction),
    Manifest(ManifestAction),
    Account(AccountAction),
    Login(LoginAction),
    Theme(ThemeAction),
    Help(HelpPage),
    Clear,
    Exit,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryAction<Add> {
    Add(Add),
    Remove { name: String, yes: bool },
    List,
    Clear { yes: bool },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceAction {
    Registry(RegistryAction<InstanceAdd>),
    Edit {
        instance: String,
        setting: Option<InstanceSetting>,
    },
    Duplicate {
        source: String,
        name: String,
    },
    Export {
        instance: String,
        output: Option<PathBuf>,
    },
    Import {
        file: PathBuf,
        name: Option<String>,
    },
    ImportFrom {
        launcher: OtherLauncher,
        instance: Option<String>,
        name: Option<String>,
    },
    Open {
        instance: String,
    },
    Migrate {
        instance: String,
        version: String,
        loader: Option<LoaderChoice>,
        to: Option<String>,
        dry_run: bool,
        backup: bool,
        remove_incompatible: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupAction {
    World(WorldBackupAction),
    Config(ConfigBackupAction),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldBackupAction {
    Create {
        instance: String,
        world: String,
        name: Option<String>,
    },
    List {
        instance: String,
        world: Option<String>,
    },
    Removed,
    Adopt {
        removed: String,
        instance: String,
    },
    Restore {
        instance: String,
        world: String,
        backup: String,
        yes: bool,
    },
    Remove {
        instance: String,
        world: String,
        backup: String,
        yes: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigBackupAction {
    Create {
        instance: String,
        name: Option<String>,
    },
    List,
    Restore {
        backup: String,
        instance: String,
        yes: bool,
    },
    Remove {
        backup: String,
        yes: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstanceAdd {
    pub name: String,
    pub version: Option<String>,
    pub loader: LoaderChoice,
    pub side: Side,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvEdit {
    Set(Vec<(String, String)>),
    Remove(String),
    Clear,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceSetting {
    Name(String),
    Description(Option<String>),
    Version(String),
    Loader(LoaderChoice),
    Memory(Option<u32>),
    Java(Option<PathBuf>),
    JvmArgs(Vec<String>),
    Resolution(Option<Resolution>),
    Demo(bool),
    QuickPlay(Option<QuickPlay>),
    QuickPlayPath(Option<PathBuf>),
    Wrapper(Vec<String>),
    Env(EnvEdit),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoaderChoice {
    Vanilla,
    Fabric(Option<String>),
    Forge(Option<String>),
    Quilt(Option<String>),
    NeoForge(Option<String>),
    Paper(Option<String>),
}

impl LoaderChoice {
    pub fn new(kind: LoaderKind, version: Option<String>) -> Self {
        match kind {
            LoaderKind::Fabric => Self::Fabric(version),
            LoaderKind::Forge => Self::Forge(version),
            LoaderKind::Quilt => Self::Quilt(version),
            LoaderKind::NeoForge => Self::NeoForge(version),
            LoaderKind::Paper => Self::Paper(version),
        }
    }

    pub fn into_spec(self) -> Option<LoaderSpec> {
        let (kind, version) = match self {
            Self::Vanilla => return None,
            Self::Fabric(version) => (LoaderKind::Fabric, version),
            Self::Forge(version) => (LoaderKind::Forge, version),
            Self::Quilt(version) => (LoaderKind::Quilt, version),
            Self::NeoForge(version) => (LoaderKind::NeoForge, version),
            Self::Paper(version) => (LoaderKind::Paper, version),
        };
        Some(LoaderSpec { kind, version })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoaderKindArg {
    Fabric,
    Forge,
    Quilt,
    NeoForge,
    Paper,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WorldAction {
    List {
        instance: String,
    },
    Import {
        instance: String,
        source: PathBuf,
        name: Option<String>,
    },
    Export {
        instance: String,
        world: String,
        output: Option<PathBuf>,
    },
    Copy {
        instance: String,
        world: String,
        target: String,
        name: Option<String>,
    },
    Rename {
        instance: String,
        world: String,
        name: String,
    },
    Remove {
        instance: String,
        world: String,
        yes: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClientAction {
    List {
        instance: String,
    },
    Remove {
        instance: String,
        client: String,
        yes: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JavaAction {
    List,
    Available,
    Install { target: String },
    Remove { component: String, yes: bool },
    Prune { yes: bool },
    Check { instance: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ServerAction {
    List {
        instance: String,
    },
    Add {
        instance: String,
        name: String,
        address: String,
    },
    Remove {
        instance: String,
        name: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum OptionsAction {
    List {
        instance: String,
        key: Option<String>,
    },
    Set {
        instance: String,
        key: String,
        value: String,
    },
    SaveDefault {
        instance: String,
    },
    ClearDefault,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConfigFileAction {
    List { instance: String },
    Edit { instance: String, file: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StopAction {
    pub instance: Option<String>,
    pub client: Option<String>,
    pub all: bool,
    pub force: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogTailAction {
    pub instance: String,
    pub client: Option<String>,
    pub follow: bool,
    pub lines: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameFileAction {
    List {
        instance: String,
        client: Option<String>,
    },
    View {
        instance: String,
        file: Option<String>,
        client: Option<String>,
    },
    Export {
        instance: String,
        file: String,
        output: Option<PathBuf>,
        client: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ContentAction {
    Search {
        query: String,
    },
    List {
        instance: String,
    },
    Install {
        instance: String,
        project: String,
        version: Option<String>,
    },
    Add {
        instance: String,
        files: Vec<PathBuf>,
    },
    Update {
        instance: String,
        project: Option<String>,
    },
    Enable {
        instance: String,
        target: String,
    },
    Disable {
        instance: String,
        target: String,
    },
    Remove {
        instance: String,
        project: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModpackAction {
    Import {
        file: PathBuf,
        name: Option<String>,
    },
    Export {
        instance: String,
        output: Option<PathBuf>,
    },
    Search {
        query: String,
    },
    Install {
        project: String,
        name: Option<String>,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SyncAction {
    pub path: Option<PathBuf>,
    pub instances: Vec<String>,
    pub dry_run: bool,
    pub keep_extra: bool,
    pub upgrade: bool,
    pub offline: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ManifestAction {
    Check {
        path: Option<PathBuf>,
    },
    Export {
        instance: Option<String>,
        all: bool,
        output: Option<PathBuf>,
        unpinned: bool,
        include_options: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountAction {
    Registry(RegistryAction<()>),
    Refresh(Option<String>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoginAction {
    Show,
    Offline,
    Account(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThemeAction {
    Show,
    List,
    Set(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KindFilter {
    Release,
    Snapshot,
    All,
}

impl KindFilter {
    pub fn allows(self, kind: VersionKind) -> bool {
        match self {
            Self::Release => kind == VersionKind::Release,
            Self::Snapshot => kind == VersionKind::Snapshot,
            Self::All => true,
        }
    }
}
