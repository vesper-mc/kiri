use std::path::PathBuf;

use kiri_meta::{loader::LoaderKind, modrinth::loader_filters};

use crate::store::Store;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ContentKind {
    Mod,
    Plugin,
    ResourcePack,
    ShaderPack,
    DataPack,
}

impl ContentKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::Plugin => "plugin",
            Self::ResourcePack => "resource pack",
            Self::ShaderPack => "shader pack",
            Self::DataPack => "datapack",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Mod | Self::Plugin => ".jar",
            Self::ResourcePack | Self::ShaderPack | Self::DataPack => ".zip",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Mod => "mod",
            Self::Plugin => "plugin",
            Self::ResourcePack => "resourcepack",
            Self::ShaderPack => "shader",
            Self::DataPack => "datapack",
        }
    }

    pub(crate) fn search_type(self) -> &'static str {
        self.id()
    }

    /// Modrinth reports datapack and plugin projects as mods.
    pub(crate) fn accepts_project_type(self, project_type: &str) -> bool {
        project_type == self.search_type()
            || (matches!(self, Self::DataPack | Self::Plugin) && project_type == "mod")
    }

    pub(crate) fn loader_filters(self, loader: Option<LoaderKind>) -> &'static [&'static str] {
        match self {
            Self::Mod => loader
                .filter(|kind| !kind.is_plugin_loader())
                .map_or(&[], loader_filters),
            Self::Plugin => loader
                .filter(|kind| kind.is_plugin_loader())
                .map_or(&[], loader_filters),
            Self::ResourcePack => &["minecraft"],
            Self::ShaderPack => &[],
            Self::DataPack => &["datapack"],
        }
    }
}

#[derive(Clone, Debug)]
pub struct ContentFiles {
    pub kind: ContentKind,
    pub directory: PathBuf,
    pub manifest: PathBuf,
    pub store: Store,
}
