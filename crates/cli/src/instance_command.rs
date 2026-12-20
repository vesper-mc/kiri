use std::io::{self, IsTerminal};

use anyhow::Result;
use kiri_command::quote_argv;
use kiri_core::{
    instance::{Instance, InstanceRegistry},
    loader::LoaderKind,
    registry::PersistedRegistry,
};

use crate::{
    action::{InstanceAction, InstanceAdd, InstanceSetting, LoaderChoice},
    context::Context,
    install::{install, install_loader, require_version},
    listed::loader_name,
    registry_command::{self, find},
    theme::{Style, Theme},
};

pub async fn execute(context: &Context, action: InstanceAction) -> Result<()> {
    let mut registry = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    match action {
        InstanceAction::Registry(action) => {
            registry_command::execute(
                &mut registry,
                action,
                true,
                &theme,
                async |registry, arguments| add(context, registry, arguments).await,
            )
            .await
        }
        InstanceAction::Edit {
            instance,
            setting: Some(setting),
        } => edit(context, &mut registry, &instance, setting).await,
        InstanceAction::Edit {
            instance,
            setting: None,
        } => {
            let rendered = settings_styled(
                find(&registry, &instance)?,
                &theme,
                io::stdout().is_terminal(),
            );
            println!("{rendered}");
            Ok(())
        }
    }
}

pub fn settings(instance: &Instance) -> String {
    settings_styled(instance, &Theme::default(), false)
}

pub fn settings_styled(instance: &Instance, theme: &Theme, colored: bool) -> String {
    let style = theme.style(colored);
    let loader = loader_name(instance);
    let loader_styled = if instance.loader.is_some() {
        style.service(&loader)
    } else {
        style.muted(&loader)
    };
    let memory = match instance.max_memory_mib {
        Some(mib) => style.text(&format!("{mib} MiB")),
        None => style.muted("default"),
    };
    let java = match &instance.java_path {
        Some(path) => style.text(&path.display().to_string()),
        None => style.muted("default"),
    };
    let jvm_args = if instance.jvm_args.is_empty() {
        style.muted("default")
    } else {
        style.text(&quote_argv(&instance.jvm_args))
    };
    format!(
        "{}{}\n{}{}\n{}{loader_styled}\n{}{memory}\n{}{java}\n{}{jvm_args}",
        style.prompt("name      "),
        style.accent(&instance.name),
        style.prompt("version   "),
        style.accent(&instance.version),
        style.prompt("loader    "),
        style.prompt("memory    "),
        style.prompt("java      "),
        style.prompt("jvm-args  "),
    )
}

/// Installs the version first, so an unknown version or a failed download leaves no instance behind.
pub async fn add(
    context: &Context,
    registry: &mut InstanceRegistry,
    arguments: InstanceAdd,
) -> Result<()> {
    let version = require_version(context, arguments.version).await?;
    let vanilla = install(context, &version).await?;
    let loader = install_loader(context, &version, &arguments.loader, Some(&vanilla), None).await?;
    let loader_summary = loader
        .as_ref()
        .map_or_else(String::new, |loader| format!(", {loader}"));
    registry.add(Instance {
        name: arguments.name.clone(),
        version: version.clone(),
        loader,
        ..Instance::default()
    })?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let detail = format!("({version}{loader_summary})");
    println!(
        "{} {} {}",
        style.info("created instance"),
        style.accent(&arguments.name),
        style.muted(&detail),
    );
    Ok(())
}

async fn edit(
    context: &Context,
    registry: &mut InstanceRegistry,
    name: &str,
    setting: InstanceSetting,
) -> Result<()> {
    let existing = find(registry, name)?.clone();
    let java = existing.java_path.as_deref();
    match setting {
        InstanceSetting::Version(version) => {
            let vanilla = install(context, &version).await?;
            let loader = match &existing.loader {
                Some(current) => {
                    let choice = choice_from_kind(current.kind);
                    install_loader(context, &version, &choice, Some(&vanilla), java).await?
                }
                None => None,
            };
            registry.update(&existing.name, |instance| {
                instance.version = version;
                instance.loader = loader;
            })?;
        }
        InstanceSetting::Loader(choice) => {
            let vanilla = match choice {
                LoaderChoice::Vanilla => None,
                _ => Some(install(context, &existing.version).await?),
            };
            let loader =
                install_loader(context, &existing.version, &choice, vanilla.as_ref(), java).await?;
            registry.update(&existing.name, |instance| instance.loader = loader)?;
        }
        InstanceSetting::Memory(memory) => {
            registry.update(&existing.name, |instance| instance.max_memory_mib = memory)?;
        }
        InstanceSetting::Java(path) => {
            registry.update(&existing.name, |instance| instance.java_path = path)?;
        }
        InstanceSetting::JvmArgs(jvm_args) => {
            registry.update(&existing.name, |instance| instance.jvm_args = jvm_args)?;
        }
    }

    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {}",
        style.info("updated instance"),
        style.accent(&existing.name)
    );
    Ok(())
}

fn choice_from_kind(kind: LoaderKind) -> LoaderChoice {
    match kind {
        LoaderKind::Fabric => LoaderChoice::Fabric(None),
        LoaderKind::Forge => LoaderChoice::Forge(None),
    }
}
