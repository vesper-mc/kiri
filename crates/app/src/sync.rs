mod applier;
mod planner;

use std::path::Path;

use kiri_core::{
    game_lock::require_stopped,
    instance::Instance,
    manifest::{
        InstanceManifest,
        reconcile::{
            FilesSyncPlan, InstancePlanKind, OptionsSyncPlan, ServersSyncPlan, ensure_matching_side,
        },
    },
    registry::instance::InstanceRegistry,
};
use kiri_meta::loader::Loader;
use kiri_mods::sync::ContentSyncPlan;
use kiri_registry::PersistedRegistry;

use crate::{App, content::ContentPlace, error::Result};

#[derive(Clone, Copy, Debug)]
pub struct SyncRequest<'a> {
    pub base_dir: &'a Path,
    pub declared: &'a [&'a InstanceManifest],
    pub upgrade: bool,
    pub keep_extra: bool,
    pub offline: bool,
}

#[derive(Clone, Debug)]
pub struct InstanceSync {
    pub declared: InstanceManifest,
    pub existing: Option<Instance>,
    pub loader: Option<Loader>,
    pub instance_plan: InstancePlanKind,
    pub options_plan: OptionsSyncPlan,
    pub servers_plan: ServersSyncPlan,
    pub files_plan: FilesSyncPlan,
    pub content_plans: Vec<ContentSync>,
}

#[derive(Clone, Debug)]
pub struct ContentSync {
    pub place: ContentPlace,
    pub plan: ContentSyncPlan,
}

impl InstanceSync {
    pub fn has_changes(&self) -> bool {
        self.instance_plan.has_changes()
            || !self.options_plan.is_empty()
            || !self.servers_plan.is_empty()
            || self.files_plan.has_changes()
            || self
                .content_plans
                .iter()
                .any(|content| content.plan.has_changes())
    }
}

impl App<'_> {
    pub async fn preview_sync(
        &self,
        registry: &InstanceRegistry,
        request: &SyncRequest<'_>,
    ) -> Result<Vec<InstanceSync>> {
        for declared in request.declared {
            if let Some(existing) = registry.entries().get(&declared.name) {
                ensure_matching_side(existing, declared)?;
            }
        }

        let mut plans = Vec::with_capacity(request.declared.len());
        for declared in request.declared {
            let existing = registry.entries().get(&declared.name).cloned();
            plans.push(self.plan_instance_sync(request, declared, existing).await?);
        }

        Ok(plans)
    }

    /// Plans every instance before it changes the first one, and returns what it did.
    pub async fn sync(
        &self,
        registry: &mut InstanceRegistry,
        request: &SyncRequest<'_>,
    ) -> Result<Vec<InstanceSync>> {
        let mut stopped = Vec::new();
        for declared in request.declared {
            if let Some(existing) = registry.entries().get(&declared.name) {
                stopped.push(require_stopped(self.paths, existing)?);
            }
        }

        let plans = self.preview_sync(registry, request).await?;
        for plan in &plans {
            self.apply_instance_sync(registry, plan, request.offline)
                .await?;
        }

        Ok(plans)
    }
}
