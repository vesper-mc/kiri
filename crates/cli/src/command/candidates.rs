use std::env;

use kiri_auth::registry::AccountRegistry;
use kiri_core::{
    install::{runtime, versions},
    instance::Instance,
    launch::java::{self, JavaSource},
    paths::Paths,
    registry::instance::InstanceRegistry,
};
use kiri_meta::{manifest::VersionKind, rules::Environment};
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

pub struct RuntimeCandidate {
    pub component: String,
    pub version: Option<String>,
    pub major_version: Option<u32>,
}

pub struct JavaPathCandidate {
    pub path: String,
    pub description: String,
}

pub struct Candidates {
    pub paths: Paths,
    pub versions: Vec<String>,
    pub instances: Vec<Instance>,
    pub accounts: Vec<AccountCandidate>,
    pub themes: Vec<ThemeEntry>,
    pub installed_runtimes: Vec<String>,
    pub available_runtimes: Vec<RuntimeCandidate>,
    pub java_paths: Vec<JavaPathCandidate>,
}

impl Candidates {
    pub fn empty(paths: Paths) -> Self {
        Self {
            paths,
            versions: Vec::new(),
            instances: Vec::new(),
            accounts: Vec::new(),
            themes: Vec::new(),
            installed_runtimes: Vec::new(),
            available_runtimes: Vec::new(),
            java_paths: Vec::new(),
        }
    }

    pub fn load(paths: Paths) -> Self {
        let environment = Environment::host();
        let (releases, others): (Vec<_>, Vec<_>) = versions::cached_manifest(&paths)
            .map(|manifest| manifest.versions)
            .unwrap_or_default()
            .into_iter()
            .partition(|entry| entry.kind == VersionKind::Release);
        let installed_runtimes = runtime::installed_components(&paths).unwrap_or_default();
        let available_runtimes: Vec<RuntimeCandidate> = runtime::cached_index(&paths)
            .and_then(|index| runtime::available_in(&index, &paths, &environment).ok())
            .unwrap_or_default()
            .into_iter()
            .map(|entry| RuntimeCandidate {
                component: entry.component,
                version: entry.version,
                major_version: entry.major_version,
            })
            .collect();
        let mut java_paths = Vec::new();
        for component in &installed_runtimes {
            if let Ok(Some(executable)) =
                runtime::find_installed_in(&paths, &environment, component)
            {
                let version = available_runtimes
                    .iter()
                    .find(|entry| entry.component == *component)
                    .and_then(|entry| entry.version.as_deref());
                let description = match version {
                    Some(version) => format!("managed · {component} ({version})"),
                    None => format!("managed · {component}"),
                };
                java_paths.push(JavaPathCandidate {
                    path: executable.to_string_lossy().into_owned(),
                    description,
                });
            }
        }

        for candidate in java::discover_candidates(
            env::var_os("JAVA_HOME").as_deref(),
            env::var_os("PATH").as_deref(),
            &java::system_jvm_roots(),
            Some(&paths.runtimes()),
        ) {
            let description = match candidate.source {
                JavaSource::JavaHome => "JAVA_HOME",
                JavaSource::Path => "PATH",
                JavaSource::System => "system",
            };
            java_paths.push(JavaPathCandidate {
                path: candidate.executable.to_string_lossy().into_owned(),
                description: description.to_owned(),
            });
        }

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
            installed_runtimes,
            available_runtimes,
            java_paths,
            paths,
        }
    }

    pub fn instance(&self, name: &str) -> Option<&Instance> {
        self.instances
            .iter()
            .find(|instance| compare_names(&instance.name, name).is_eq())
    }
}
