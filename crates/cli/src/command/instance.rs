use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
};

use anyhow::Result;
use kiri_command::{Command, Many, Suggestion, U32, Word, quote_argv};
use kiri_core::{
    instance::{Instance, QuickPlay, Resolution},
    registry::instance::InstanceRegistry,
};
use kiri_loader::{fabric, forge, neoforge, quilt};
use kiri_meta::loader::LoaderKind;
use kiri_registry::PersistedRegistry;

use crate::{
    command::{
        Ctx, FilePath, Node,
        action::{
            Action, EnvEdit, InstanceAction, InstanceAdd, InstanceSetting, LoaderChoice,
            RegistryAction,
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
        InstanceAction::Duplicate { source, name } => {
            duplicate(context, registry, &source, &name).await
        }
        InstanceAction::Export { instance, output } => {
            export(context, registry, &instance, output).await
        }
        InstanceAction::Import { file, name } => import(context, registry, &file, name).await,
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
    let resolution = match instance.resolution {
        Some(resolution) => style.text(&format!("{}x{}", resolution.width, resolution.height)),
        None => style.muted("auto"),
    };
    let demo = if instance.demo {
        style.text("on")
    } else {
        style.muted("off")
    };
    let quick_play = match &instance.quick_play {
        Some(QuickPlay::Singleplayer(world)) => style.text(&format!("singleplayer {world}")),
        Some(QuickPlay::Multiplayer(address)) => style.text(&format!("multiplayer {address}")),
        Some(QuickPlay::Realms(id)) => style.text(&format!("realms {id}")),
        None => style.muted("default"),
    };
    let quick_play_path = match &instance.quick_play_path {
        Some(path) => style.text(&path.display().to_string()),
        None => style.muted("default"),
    };
    let wrapper = if instance.wrapper_command.is_empty() {
        style.muted("default")
    } else {
        style.text(&quote_argv(&instance.wrapper_command))
    };
    let env = if instance.env.is_empty() {
        style.muted("default")
    } else {
        let formatted = instance
            .env
            .iter()
            .map(|(key, value)| format!("{key}={}", kiri_command::quote(value)))
            .collect::<Vec<_>>()
            .join(" ");
        style.text(&formatted)
    };
    format!(
        "{}{}\n{}{}\n{}{loader_styled}\n{}{memory}\n{}{java}\n{}{jvm_args}\n{}{resolution}\n{}{demo}\n{}{quick_play}\n{}{quick_play_path}\n{}{wrapper}\n{}{env}",
        style.prompt("name             "),
        style.accent(&instance.name),
        style.prompt("version          "),
        style.accent(&instance.version),
        style.prompt("loader           "),
        style.prompt("memory           "),
        style.prompt("java             "),
        style.prompt("jvm-args         "),
        style.prompt("resolution       "),
        style.prompt("demo             "),
        style.prompt("quick-play       "),
        style.prompt("quick-play-path  "),
        style.prompt("wrapper          "),
        style.prompt("env              "),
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
        InstanceSetting::Resolution(resolution) => {
            registry.update(&existing.name, |instance| instance.resolution = resolution)?;
        }
        InstanceSetting::Demo(demo) => {
            registry.update(&existing.name, |instance| instance.demo = demo)?;
        }
        InstanceSetting::QuickPlay(quick_play) => {
            registry.update(&existing.name, |instance| instance.quick_play = quick_play)?;
        }
        InstanceSetting::QuickPlayPath(quick_play_path) => {
            registry.update(&existing.name, |instance| {
                instance.quick_play_path = quick_play_path;
            })?;
        }
        InstanceSetting::Wrapper(wrapper_command) => {
            registry.update(&existing.name, |instance| {
                instance.wrapper_command = wrapper_command;
            })?;
        }
        InstanceSetting::Env(EnvEdit::Set(entries)) => {
            registry.update(&existing.name, |instance| {
                for (key, value) in entries {
                    instance.env.insert(key, value);
                }
            })?;
        }
        InstanceSetting::Env(EnvEdit::Remove(key)) => {
            registry.update(&existing.name, |instance| {
                instance.env.remove(&key);
            })?;
        }
        InstanceSetting::Env(EnvEdit::Clear) => {
            registry.update(&existing.name, |instance| {
                instance.env.clear();
            })?;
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

async fn duplicate(
    context: &Context,
    mut registry: InstanceRegistry,
    source: &str,
    name: &str,
) -> Result<()> {
    let stored_source = find(&registry, source)?.name.clone();
    let target_name = name.to_owned();
    let source_name = stored_source.clone();
    let duplicated =
        tokio::task::spawn_blocking(move || registry.duplicate(&source_name, &target_name))
            .await??;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    println!(
        "{} {} {} {}",
        style.info("duplicated instance"),
        style.accent(&stored_source),
        style.muted("to"),
        style.accent(&duplicated.name),
    );
    Ok(())
}

async fn export(
    context: &Context,
    registry: InstanceRegistry,
    instance: &str,
    output: Option<PathBuf>,
) -> Result<()> {
    let stored_name = find(&registry, instance)?.name.clone();
    let output = output.unwrap_or_else(|| PathBuf::from(format!("{stored_name}.zip")));
    let source_name = stored_name.clone();
    let output_path = output.clone();
    let files =
        tokio::task::spawn_blocking(move || registry.export(&source_name, &output_path)).await??;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let count = format!("({files} files)");
    println!(
        "{} {} {} {} {}",
        style.info("exported instance"),
        style.accent(&stored_name),
        style.muted("to"),
        style.accent(&output.display().to_string()),
        style.muted(&count),
    );
    Ok(())
}

async fn import(
    context: &Context,
    mut registry: InstanceRegistry,
    file: &Path,
    name: Option<String>,
) -> Result<()> {
    let target_name = name.unwrap_or_else(|| default_instance_name(file));
    let archive_path = file.to_path_buf();
    let imported =
        tokio::task::spawn_blocking(move || registry.import(&archive_path, &target_name)).await??;
    let loader_summary = imported
        .loader
        .as_ref()
        .map_or_else(String::new, |loader| format!(", {loader}"));
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let detail = format!("({}{loader_summary})", imported.version);
    println!(
        "{} {} {}",
        style.info("imported instance"),
        style.accent(&imported.name),
        style.muted(&detail),
    );
    Ok(())
}

fn default_instance_name(path: &Path) -> String {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("instance");
    let mut result = String::with_capacity(stem.len());
    let mut previous_dash = false;
    for ch in stem.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' || ch == '.' {
            result.push(ch);
            previous_dash = false;
        } else if !previous_dash {
            result.push('-');
            previous_dash = true;
        }
    }

    let trimmed = result.trim_start_matches(['.', '-']).trim_end_matches('-');
    if trimmed.is_empty() {
        "instance".to_owned()
    } else {
        trimmed.to_owned()
    }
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
        .then(duplicate_command())
        .then(export_command())
        .then(import_command())
        .then(registry::remove(
            "instance",
            instance_names(),
            registry_action,
        ))
        .then(registry::clear("Remove every instance", registry_action))
}

fn duplicate_command() -> Node {
    Command::literal("duplicate")
        .help("Copy an instance, including its settings, mods, and worlds")
        .then(
            Command::arg("source", instance_names())
                .help("Instance to duplicate")
                .then(
                    Command::arg("name", Word::new())
                        .help("Name for the new instance")
                        .executes(|ctx| {
                            Ok(Action::Instance(InstanceAction::Duplicate {
                                source: string(ctx, "source"),
                                name: string(ctx, "name"),
                            }))
                        }),
                ),
        )
}

fn export_command() -> Node {
    Command::literal("export")
        .help("Export an instance to a zip archive")
        .then(
            Command::arg("instance", instance_names())
                .help("Instance to export")
                .executes(|ctx| {
                    Ok(Action::Instance(InstanceAction::Export {
                        instance: string(ctx, "instance"),
                        output: None,
                    }))
                })
                .then(
                    Command::arg("output", FilePath)
                        .help("Optional output zip path")
                        .executes(|ctx| {
                            Ok(Action::Instance(InstanceAction::Export {
                                instance: string(ctx, "instance"),
                                output: Some(PathBuf::from(string(ctx, "output"))),
                            }))
                        }),
                ),
        )
}

fn import_command() -> Node {
    Command::literal("import")
        .help("Import an instance from a zip archive")
        .then(
            Command::arg("file", FilePath)
                .help("Path to the instance zip archive")
                .executes(|ctx| {
                    Ok(Action::Instance(InstanceAction::Import {
                        file: PathBuf::from(string(ctx, "file")),
                        name: None,
                    }))
                })
                .then(
                    Command::arg("name", Word::new())
                        .help("Optional name for the imported instance")
                        .executes(|ctx| {
                            Ok(Action::Instance(InstanceAction::Import {
                                file: PathBuf::from(string(ctx, "file")),
                                name: Some(string(ctx, "name")),
                            }))
                        }),
                ),
        )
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
                )
                .then(
                    Command::literal("resolution")
                        .help("Window size (width height, auto, or default)")
                        .then(default_value(InstanceSetting::Resolution(None)))
                        .then(
                            Command::literal("auto")
                                .help("Use Minecraft's default window size")
                                .executes(|ctx| Ok(set(ctx, InstanceSetting::Resolution(None)))),
                        )
                        .then(
                            Command::arg("width", U32).help("Window width").then(
                                Command::arg("height", U32)
                                    .help("Window height")
                                    .executes(|ctx| {
                                        let width = *ctx.get::<u32>("width");
                                        let height = *ctx.get::<u32>("height");
                                        if width == 0 || height == 0 {
                                            return Err(
                                                "resolution dimensions must be greater than zero"
                                                    .to_owned(),
                                            );
                                        }
                                        Ok(set(
                                            ctx,
                                            InstanceSetting::Resolution(Some(Resolution {
                                                width,
                                                height,
                                            })),
                                        ))
                                    }),
                            ),
                        ),
                )
                .then(
                    Command::literal("demo")
                        .help("Launch in demo mode")
                        .then(default_value(InstanceSetting::Demo(false)))
                        .then(
                            Command::literal("on")
                                .help("Enable demo mode")
                                .executes(|ctx| Ok(set(ctx, InstanceSetting::Demo(true)))),
                        )
                        .then(
                            Command::literal("off")
                                .help("Disable demo mode")
                                .executes(|ctx| Ok(set(ctx, InstanceSetting::Demo(false)))),
                        ),
                )
                .then(
                    Command::literal("quick-play")
                        .help("Load straight into a world, server, or Realm")
                        .then(default_value(InstanceSetting::QuickPlay(None)))
                        .then(
                            Command::literal("singleplayer")
                                .help("Open a singleplayer world")
                                .then(
                                    Command::arg("world", Word::new())
                                        .help("World folder name")
                                        .executes(|ctx| {
                                            Ok(set(
                                                ctx,
                                                InstanceSetting::QuickPlay(Some(
                                                    QuickPlay::Singleplayer(string(ctx, "world")),
                                                )),
                                            ))
                                        }),
                                ),
                        )
                        .then(
                            Command::literal("multiplayer")
                                .help("Connect to a multiplayer server")
                                .then(
                                    Command::arg("address", Word::new())
                                        .help("Server host or host:port")
                                        .executes(|ctx| {
                                            Ok(set(
                                                ctx,
                                                InstanceSetting::QuickPlay(Some(
                                                    QuickPlay::Multiplayer(string(ctx, "address")),
                                                )),
                                            ))
                                        }),
                                ),
                        )
                        .then(
                            Command::literal("realms").help("Join a Realm by ID").then(
                                Command::arg("id", Word::new())
                                    .help("Realm ID")
                                    .executes(|ctx| {
                                        Ok(set(
                                            ctx,
                                            InstanceSetting::QuickPlay(Some(QuickPlay::Realms(
                                                string(ctx, "id"),
                                            ))),
                                        ))
                                    }),
                            ),
                        ),
                )
                .then(
                    Command::literal("quick-play-path")
                        .help("Path for the Quick Play history JSON")
                        .then(default_value(InstanceSetting::QuickPlayPath(None)))
                        .then(
                            Command::arg("path", FilePath)
                                .help("Output JSON file path")
                                .executes(|ctx| {
                                    Ok(set(
                                        ctx,
                                        InstanceSetting::QuickPlayPath(Some(PathBuf::from(
                                            string(ctx, "path"),
                                        ))),
                                    ))
                                }),
                        ),
                )
                .then(
                    Command::literal("wrapper")
                        .help("Wrapper command run before Java (e.g. gamemoderun)")
                        .then(default_value(InstanceSetting::Wrapper(Vec::new())))
                        .then(
                            Command::arg("command", Many::new(Word::new()))
                                .help("Wrapper executable and its arguments; replaces the current one")
                                .executes(|ctx| {
                                    let args = ctx.get::<Vec<String>>("command").clone();
                                    if args.first().is_some_and(|first| first.trim().is_empty()) {
                                        return Err("wrapper command cannot be empty".to_owned());
                                    }
                                    Ok(set(ctx, InstanceSetting::Wrapper(args)))
                                }),
                        ),
                )
                .then(env_node()),
        )
}

fn env_node() -> Node {
    let env_keys = Word::new().suggests(|ctx: Ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .map(|instance| instance.env.keys().cloned().map(Suggestion::new).collect())
            .unwrap_or_default()
    });
    Command::literal("env")
        .help("Environment variables for the game process")
        .then(default_value(InstanceSetting::Env(EnvEdit::Clear)))
        .then(
            Command::literal("unset")
                .help("Remove an environment variable")
                .then(
                    Command::arg("key", env_keys)
                        .help("Environment variable name")
                        .executes(|ctx| {
                            Ok(set(
                                ctx,
                                InstanceSetting::Env(EnvEdit::Remove(string(ctx, "key"))),
                            ))
                        }),
                ),
        )
        .then(
            Command::arg("vars", Many::new(Word::new()))
                .help("KEY=VALUE entries to set (merges with existing)")
                .executes(|ctx| {
                    let entries = ctx
                        .get::<Vec<String>>("vars")
                        .iter()
                        .map(|raw| parse_env_entry(raw))
                        .collect::<Result<Vec<_>, _>>()?;
                    Ok(set(ctx, InstanceSetting::Env(EnvEdit::Set(entries))))
                }),
        )
}

fn parse_env_entry(raw: &str) -> std::result::Result<(String, String), String> {
    let Some((key, value)) = raw.split_once('=') else {
        return Err(format!(
            "invalid environment variable '{raw}': expected KEY=VALUE"
        ));
    };
    if key.is_empty() {
        return Err(format!(
            "invalid environment variable '{raw}': name cannot be empty"
        ));
    }
    if key.contains('\0') || value.contains('\0') {
        return Err("environment variable cannot contain NUL".to_owned());
    }
    Ok((key.to_owned(), value.to_owned()))
}
