use std::path::PathBuf;

use kiri_command::HelpPage;
use kiri_core::{
    instance::{QuickPlay, Resolution},
    launch::LaunchOptions,
};
use kiri_meta::manifest::VersionKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Versions(KindFilter),
    Loaders {
        kind: LoaderKindArg,
        version: Option<String>,
    },
    Run {
        version: Option<String>,
        dry_run: bool,
        offline: bool,
        options: LaunchOptions,
    },
    Launch {
        instance: String,
        dry_run: bool,
        offline: bool,
        options: LaunchOptions,
    },
    Instance(InstanceAction),
    Backup(BackupAction),
    Mod(ModAction),
    Modpack(ModpackAction),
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
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnvEdit {
    Set(Vec<(String, String)>),
    Remove(String),
    Clear,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstanceSetting {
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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoaderKindArg {
    Fabric,
    Forge,
    Quilt,
    NeoForge,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ModAction {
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
