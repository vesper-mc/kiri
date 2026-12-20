use std::{
    io::{self, IsTerminal},
    path::PathBuf,
};

use anyhow::Result;
use kiri_command::{Command, Many, Suggestion, U32, Word, quote_argv};
use kiri_core::{instance::Instance, registry::instance::InstanceRegistry};
use kiri_loader::{fabric, forge, neoforge, quilt};
use kiri_meta::loader::LoaderKind;
use kiri_registry::PersistedRegistry;

use crate::{
    command::{
        Ctx, FilePath, Node,
        action::{
            Action, InstanceAction, InstanceAdd, InstanceSetting, LoaderChoice, RegistryAction,
        },
        game_versions,
        install::{install, install_loader, require_version},
        instance_names,
        listed::loader_name,
        loader_tag::{fabric_tag, forge_tags, neoforge_tag, quilt_tag},
        registry::{self, find},
        string,
    },
    context::Context,
    theme::{Style, Theme},
};

pub async fn execute(context: &Context, action: InstanceAction) -> Result<()> {
    let mut registry = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    match action {
        InstanceAction::Registry(action) => {
            registry::execute(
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

/// Installs first so failures leave no instance behind.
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
        LoaderKind::Quilt => LoaderChoice::Quilt(None),
        LoaderKind::NeoForge => LoaderChoice::NeoForge(None),
    }
}

type MinecraftVersion = fn(Ctx) -> Option<String>;
type Finish = fn(Ctx, LoaderChoice) -> Action;

fn registry_action(action: RegistryAction<InstanceAdd>) -> Action {
    Action::Instance(InstanceAction::Registry(action))
}

pub(crate) fn command() -> Node {
    Command::literal("instance")
        .help("Manage instances")
        .executes(|_| Ok(registry_action(RegistryAction::List)))
        .then(registry::list("List the instances", registry_action))
        .then(add_command())
        .then(edit_command())
        .then(registry::remove(
            "instance",
            instance_names(),
            registry_action,
        ))
        .then(registry::clear("Remove every instance", registry_action))
}

fn adding(name: String, version: Option<String>, loader: LoaderChoice) -> Action {
    registry_action(RegistryAction::Add(InstanceAdd {
        name,
        version,
        loader,
    }))
}

fn add_command() -> Node {
    let minecraft_version: MinecraftVersion = |ctx| Some(string(ctx, "version"));
    let finish: Finish =
        |ctx, loader| adding(string(ctx, "name"), Some(string(ctx, "version")), loader);
    Command::literal("add").help("Create an instance").then(
        Command::arg("name", Word::new())
            .help("Name for the new instance")
            .executes(|ctx| Ok(adding(string(ctx, "name"), None, LoaderChoice::Vanilla)))
            .then(
                Command::arg("version", game_versions())
                    .help("Minecraft version; omit it to see the latest ones")
                    .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Vanilla)))
                    .then(fabric_node(minecraft_version, finish))
                    .then(forge_node(minecraft_version, finish))
                    .then(quilt_node(minecraft_version, finish))
                    .then(neoforge_node(minecraft_version, finish)),
            ),
    )
}

fn fabric_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| fabric::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match fabric_tag(&entry) {
                    Some(tag) => Suggestion::described(entry.version, tag),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("fabric")
        .help("Fabric mod loader")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Fabric(None))))
        .then(
            Command::arg("loader-version", versions)
                .help("Fabric loader version; omit it for the latest stable")
                .executes(move |ctx| {
                    Ok(finish(
                        ctx,
                        LoaderChoice::Fabric(Some(string(ctx, "loader-version"))),
                    ))
                }),
        )
}

fn forge_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| forge::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match forge_tags(&entry) {
                    Some(tags) => Suggestion::described(entry.version, tags),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("forge")
        .help("Forge mod loader")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Forge(None))))
        .then(
            Command::arg("loader-version", versions)
                .help("Forge version; omit it for the recommended one")
                .executes(move |ctx| {
                    Ok(finish(
                        ctx,
                        LoaderChoice::Forge(Some(string(ctx, "loader-version"))),
                    ))
                }),
        )
}

fn quilt_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| quilt::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match quilt_tag(&entry) {
                    Some(tag) => Suggestion::described(entry.version, tag),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("quilt")
        .help("Quilt mod loader")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::Quilt(None))))
        .then(
            Command::arg("loader-version", versions)
                .help("Quilt loader version; omit it for the latest stable")
                .executes(move |ctx| {
                    Ok(finish(
                        ctx,
                        LoaderChoice::Quilt(Some(string(ctx, "loader-version"))),
                    ))
                }),
        )
}

fn neoforge_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| neoforge::cached_versions(&ctx.source.paths.loader(), &version))
                .unwrap_or_default()
                .into_iter()
                .map(|entry| match neoforge_tag(&entry) {
                    Some(tag) => Suggestion::described(entry.version, tag),
                    None => Suggestion::new(entry.version),
                })
                .collect()
        })
        .preserve_order();
    Command::literal("neoforge")
        .help("NeoForge mod loader")
        .executes(move |ctx| Ok(finish(ctx, LoaderChoice::NeoForge(None))))
        .then(
            Command::arg("loader-version", versions)
                .help("NeoForge version; omit it for the latest stable")
                .executes(move |ctx| {
                    Ok(finish(
                        ctx,
                        LoaderChoice::NeoForge(Some(string(ctx, "loader-version"))),
                    ))
                }),
        )
}

fn editing(ctx: Ctx, setting: Option<InstanceSetting>) -> Action {
    Action::Instance(InstanceAction::Edit {
        instance: string(ctx, "instance"),
        setting,
    })
}

fn set(ctx: Ctx, setting: InstanceSetting) -> Action {
    editing(ctx, Some(setting))
}

fn default_value(setting: InstanceSetting) -> Node {
    Command::literal("default")
        .help("Use the default")
        .executes(move |ctx| Ok(set(ctx, setting.clone())))
}

fn edit_command() -> Node {
    let minecraft_version: MinecraftVersion = |ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .map(|instance| instance.version.clone())
    };
    let finish: Finish = |ctx, loader| set(ctx, InstanceSetting::Loader(loader));
    Command::literal("edit")
        .help("Change settings of an instance, keeping its worlds; without a setting, show them")
        .then(
            Command::arg("instance", instance_names())
                .help("Instance to edit")
                .executes(|ctx| Ok(editing(ctx, None)))
                .then(
                    Command::literal("version")
                        .help("Change the Minecraft version")
                        .then(
                            Command::arg("version", game_versions())
                                .help("Minecraft version")
                                .executes(|ctx| {
                                    Ok(set(ctx, InstanceSetting::Version(string(ctx, "version"))))
                                }),
                        ),
                )
                .then(
                    Command::literal("loader")
                        .help("Switch the mod loader")
                        .then(
                            Command::literal("vanilla")
                                .help("Remove the mod loader")
                                .executes(|ctx| {
                                    Ok(set(ctx, InstanceSetting::Loader(LoaderChoice::Vanilla)))
                                }),
                        )
                        .then(fabric_node(minecraft_version, finish))
                        .then(forge_node(minecraft_version, finish))
                        .then(quilt_node(minecraft_version, finish))
                        .then(neoforge_node(minecraft_version, finish)),
                )
                .then(
                    Command::literal("memory")
                        .help("Maximum heap size")
                        .then(default_value(InstanceSetting::Memory(None)))
                        .then(
                            Command::arg("mib", U32)
                                .help("Maximum heap size in MiB")
                                .executes(|ctx| {
                                    Ok(set(
                                        ctx,
                                        InstanceSetting::Memory(Some(*ctx.get::<u32>("mib"))),
                                    ))
                                }),
                        ),
                )
                .then(
                    Command::literal("java")
                        .help("Java executable to use instead of the Mojang runtime")
                        .then(default_value(InstanceSetting::Java(None)))
                        .then(
                            Command::arg("path", FilePath)
                                .help("Path of the Java executable")
                                .executes(|ctx| {
                                    Ok(set(
                                        ctx,
                                        InstanceSetting::Java(Some(PathBuf::from(string(
                                            ctx, "path",
                                        )))),
                                    ))
                                }),
                        ),
                )
                .then(
                    Command::literal("jvm-args")
                        .help("Extra JVM arguments")
                        .then(default_value(InstanceSetting::JvmArgs(Vec::new())))
                        .then(
                            Command::arg("args", Many::new(Word::new()))
                                .help("Extra JVM arguments; they replace the current ones")
                                .executes(|ctx| {
                                    Ok(set(
                                        ctx,
                                        InstanceSetting::JvmArgs(
                                            ctx.get::<Vec<String>>("args").clone(),
                                        ),
                                    ))
                                }),
                        ),
                ),
        )
}
