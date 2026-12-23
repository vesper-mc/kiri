use kiri_auth::registry::AccountRegistry;
use kiri_core::{
    install::versions, instance::Instance, paths::Paths, registry::instance::InstanceRegistry,
};
use kiri_meta::manifest::VersionKind;
use kiri_registry::{
    PersistedRegistry,
    nameable::{Nameable, compare_names},
};

use crate::{
    command::listed::kind_of,
    theme::{self, ThemeEntry},
};

pub struct AccountCandidate {
    pub name: String,
    pub kind: &'static str,
}

pub struct Candidates {
    pub paths: Paths,
    pub versions: Vec<String>,
    pub instances: Vec<Instance>,
    pub accounts: Vec<AccountCandidate>,
    pub themes: Vec<ThemeEntry>,
}

impl Candidates {
    pub fn empty(paths: Paths) -> Self {
        Self {
            paths,
            versions: Vec::new(),
            instances: Vec::new(),
            accounts: Vec::new(),
            themes: Vec::new(),
        }
    }

    pub fn load(paths: Paths) -> Self {
        let (releases, others): (Vec<_>, Vec<_>) = versions::cached_manifest(&paths)
            .map(|manifest| manifest.versions)
            .unwrap_or_default()
            .into_iter()
            .partition(|entry| entry.kind == VersionKind::Release);
        Self {
            versions: releases
                .into_iter()
                .chain(others)
                .map(|entry| entry.id)
                .collect(),
            instances: InstanceRegistry::load(&paths)
                .map(|registry| registry.entries().iter().cloned().collect())
                .unwrap_or_default(),
            accounts: AccountRegistry::load(paths.accounts_file())
                .map(|registry| {
                    registry
                        .entries()
                        .iter()
                        .map(|account| AccountCandidate {
                            name: account.name().to_owned(),
                            kind: kind_of(account),
                        })
                        .collect()
                })
                .unwrap_or_default(),
            themes: theme::list(&paths),
            paths,
        }
    }

    pub fn instance(&self, name: &str) -> Option<&Instance> {
        self.instances
            .iter()
            .find(|instance| compare_names(&instance.name, name).is_eq())
    }
}
