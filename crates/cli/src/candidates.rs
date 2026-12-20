use kiri_core::{
    account_registry::AccountRegistry,
    instance::{Instance, InstanceRegistry},
    nameable::Nameable,
    paths::Paths,
    registry::PersistedRegistry,
    versions,
};
use kiri_meta::manifest::VersionKind;

use crate::{
    listed::kind_of,
    theme::{self, ThemeEntry},
};

pub struct AccountCandidate {
    pub name: String,
    pub kind: &'static str,
}

/// What the commands suggest, read from disk only: releases come before other versions, each newest first.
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
            accounts: AccountRegistry::load(&paths)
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
            .find(|instance| instance.name.eq_ignore_ascii_case(name))
    }
}
