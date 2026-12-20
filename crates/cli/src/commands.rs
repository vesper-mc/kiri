use std::path::PathBuf;

use kiri_command::{
    Argument, Command, CommandManager, Context, Many, Reader, Suggestion, U32, UnterminatedQuote,
    Word, help_target,
};
use kiri_core::{fabric, forge};

use crate::{
    action::{
        AccountAction, Action, InstanceAction, InstanceAdd, InstanceSetting, KindFilter,
        LoaderChoice, LoaderKindArg, LoginAction, RegistryAction, ThemeAction,
    },
    candidates::Candidates,
    listed::loader_name,
    loader_tag::{fabric_tag, forge_tags},
    path_complete,
};

pub type Commands = CommandManager<Candidates, Action>;

type Node = Command<Candidates, Action>;
type Ctx<'a, 'b> = &'a Context<'b, Candidates, Action>;
type Words = Word<Candidates, Action>;
type MinecraftVersion = fn(Ctx) -> Option<String>;
type Finish = fn(Ctx, LoaderChoice) -> Action;
type Wrap<Add> = fn(RegistryAction<Add>) -> Action;

pub fn build() -> Commands {
    CommandManager::new(vec![
        versions(),
        loaders(),
        run(),
        launch(),
        instance(),
        account(),
        login(),
        theme(),
        help(),
        Command::literal("clear")
            .help("Clear the screen")
            .executes(|_| Ok(Action::Clear)),
        Command::literal("exit")
            .help("Leave the shell")
            .executes(|_| Ok(Action::Exit)),
    ])
}

pub fn parse(commands: &Commands, candidates: &Candidates, input: &str) -> Result<Action, String> {
    match help_target(input) {
        Some("") => Ok(Action::Help(commands.overview_page())),
        Some(target) => commands.help_page(candidates, target).map(Action::Help),
        None => commands.execute(candidates, input),
    }
}

struct CommandInput;

impl Argument<Candidates, Action> for CommandInput {
    type Value = String;
    type Error = std::convert::Infallible;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<String, Self::Error> {
        Ok(reader.read_rest().to_string())
    }

    fn suggest(&self, typed: &str, ctx: Ctx, out: &mut Vec<Suggestion>) {
        out.extend(ctx.commands().suggest(ctx.source, typed, typed.len()).items);
    }

    fn is_greedy(&self) -> bool {
        true
    }
}

struct FilePath;

impl Argument<Candidates, Action> for FilePath {
    type Value = String;
    type Error = UnterminatedQuote;

    fn parse(&self, reader: &mut Reader, _: Ctx) -> Result<String, Self::Error> {
        reader.read_token()
    }

    fn suggest(&self, typed: &str, _: Ctx, out: &mut Vec<Suggestion>) {
        out.extend(path_complete::suggest_paths(typed));
    }

    fn preserve_order(&self) -> bool {
        true
    }
}

fn string(ctx: Ctx, name: &str) -> String {
    ctx.get::<String>(name).clone()
}

fn game_versions() -> Words {
    Words::new()
        .suggests(|ctx| ctx.source.versions.iter().map(Suggestion::new).collect())
        .preserve_order()
}

fn instance_names() -> Words {
    Words::new().suggests(|ctx| {
        ctx.source
            .instances
            .iter()
            .map(|instance| {
                Suggestion::described(
                    &instance.name,
                    format!("{} · {}", instance.version, loader_name(instance)),
                )
            })
            .collect()
    })
}

fn account_names() -> Words {
    Words::new().suggests(|ctx| {
        ctx.source
            .accounts
            .iter()
            .map(|account| Suggestion::described(&account.name, account.kind))
            .collect()
    })
}

fn theme_names() -> Words {
    Words::new()
        .suggests(|ctx| {
            ctx.source
                .themes
                .iter()
                .map(|entry| Suggestion::described(&entry.name, entry.source.as_str()))
                .collect()
        })
        .preserve_order()
}

fn versions() -> Node {
    let filter = |name: &str, help: &str, kind: KindFilter| {
        Command::literal(name)
            .help(help)
            .executes(move |_| Ok(Action::Versions(kind)))
    };
    Command::literal("versions")
        .help("List available Minecraft versions")
        .executes(|_| Ok(Action::Versions(KindFilter::Release)))
        .then(filter("release", "Only releases", KindFilter::Release))
        .then(filter("snapshot", "Only snapshots", KindFilter::Snapshot))
        .then(filter("all", "Every version", KindFilter::All))
}

fn loaders() -> Node {
    let kind = |name: &str, kind: LoaderKindArg| {
        Command::literal(name)
            .executes(move |_| {
                Ok(Action::Loaders {
                    kind,
                    version: None,
                })
            })
            .then(
                Command::arg("version", game_versions())
                    .help("Minecraft version")
                    .executes(move |ctx| {
                        Ok(Action::Loaders {
                            kind,
                            version: Some(string(ctx, "version")),
                        })
                    }),
            )
    };
    Command::literal("loaders")
        .help("List available mod loader versions for a Minecraft version")
        .then(kind("fabric", LoaderKindArg::Fabric))
        .then(kind("forge", LoaderKindArg::Forge))
}

fn run() -> Node {
    Command::literal("run")
        .help("Launch a version, creating an instance named after it if there is none")
        .executes(|_| Ok(Action::Run { version: None }))
        .then(
            Command::arg("version", game_versions())
                .help("Minecraft version")
                .executes(|ctx| {
                    Ok(Action::Run {
                        version: Some(string(ctx, "version")),
                    })
                }),
        )
}

fn launch() -> Node {
    let launching = |ctx: Ctx, dry_run| {
        Ok(Action::Launch {
            instance: string(ctx, "instance"),
            dry_run,
        })
    };
    Command::literal("launch").help("Launch an instance").then(
        Command::arg("instance", instance_names())
            .help("Instance to launch")
            .executes(move |ctx| launching(ctx, false))
            .then(
                Command::literal("dry-run")
                    .help("Print the full command instead of running it")
                    .executes(move |ctx| launching(ctx, true)),
            ),
    )
}

fn yes_flag(executes: impl Fn(Ctx) -> Action + 'static) -> Node {
    Command::literal("--yes")
        .help("Do not ask for confirmation")
        .executes(move |ctx| Ok(executes(ctx)))
}

fn list<Add: 'static>(help: &str, wrap: Wrap<Add>) -> Node {
    Command::literal("list")
        .help(help)
        .executes(move |_| Ok(wrap(RegistryAction::List)))
}

fn remove<Add: 'static>(argument: &'static str, names: Words, wrap: Wrap<Add>) -> Node {
    let removing = move |ctx: Ctx, yes| {
        wrap(RegistryAction::Remove {
            name: string(ctx, argument),
            yes,
        })
    };
    Command::literal("remove").help("Remove one").then(
        Command::arg(argument, names)
            .executes(move |ctx| Ok(removing(ctx, false)))
            .then(yes_flag(move |ctx| removing(ctx, true))),
    )
}

fn clear<Add: 'static>(help: &str, wrap: Wrap<Add>) -> Node {
    Command::literal("clear")
        .help(help)
        .executes(move |_| Ok(wrap(RegistryAction::Clear { yes: false })))
        .then(yes_flag(move |_| wrap(RegistryAction::Clear { yes: true })))
}

fn instance_registry(action: RegistryAction<InstanceAdd>) -> Action {
    Action::Instance(InstanceAction::Registry(action))
}

fn account_registry(action: RegistryAction<()>) -> Action {
    Action::Account(AccountAction::Registry(action))
}

fn instance() -> Node {
    Command::literal("instance")
        .help("Manage instances")
        .executes(|_| Ok(instance_registry(RegistryAction::List)))
        .then(list("List the instances", instance_registry))
        .then(instance_add())
        .then(instance_edit())
        .then(remove("instance", instance_names(), instance_registry))
        .then(clear("Remove every instance", instance_registry))
}

fn adding(name: String, version: Option<String>, loader: LoaderChoice) -> Action {
    instance_registry(RegistryAction::Add(InstanceAdd {
        name,
        version,
        loader,
    }))
}

fn instance_add() -> Node {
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
                    .then(forge_node(minecraft_version, finish)),
            ),
    )
}

fn fabric_node(minecraft_version: MinecraftVersion, finish: Finish) -> Node {
    let versions = Word::new()
        .suggests(move |ctx| {
            minecraft_version(ctx)
                .map(|version| fabric::cached_versions(&ctx.source.paths, &version))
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
                .map(|version| forge::cached_versions(&ctx.source.paths, &version))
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

fn instance_edit() -> Node {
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
                        .then(forge_node(minecraft_version, finish)),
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

fn account() -> Node {
    Command::literal("account")
        .help("Manage accounts")
        .executes(|_| Ok(account_registry(RegistryAction::List)))
        .then(list("List the accounts", account_registry))
        .then(
            Command::literal("add")
                .help("Sign in with a Microsoft account; KIRI_MICROSOFT_CLIENT_ID overrides the client id")
                .executes(|_| Ok(account_registry(RegistryAction::Add(())))),
        )
        .then(remove("account", account_names(), account_registry))
        .then(clear("Remove every account", account_registry))
        .then(
            Command::literal("refresh")
                .help("Sign in again with the saved Microsoft login; every Microsoft account when none is given")
                .executes(|_| Ok(Action::Account(AccountAction::Refresh(None))))
                .then(
                    Command::arg("account", account_names())
                        .help("Account to refresh")
                        .executes(|ctx| {
                            Ok(Action::Account(AccountAction::Refresh(Some(string(
                                ctx, "account",
                            )))))
                        }),
                ),
        )
}

fn login() -> Node {
    Command::literal("login")
        .help("Show or switch the account used to launch instances")
        .executes(|_| Ok(Action::Login(LoginAction::Show)))
        .then(
            Command::literal("offline")
                .help("Play offline as Player instead of as a saved account")
                .executes(|_| Ok(Action::Login(LoginAction::Offline))),
        )
        .then(
            Command::arg("account", account_names())
                .help("Account to log in as")
                .executes(|ctx| Ok(Action::Login(LoginAction::Account(string(ctx, "account"))))),
        )
}

fn theme() -> Node {
    Command::literal("theme")
        .help("Show, list, or switch the CLI color theme")
        .executes(|_| Ok(Action::Theme(ThemeAction::Show)))
        .then(
            Command::literal("list")
                .help("List available bundled and custom themes")
                .executes(|_| Ok(Action::Theme(ThemeAction::List))),
        )
        .then(
            Command::arg("name", theme_names())
                .help("Theme name")
                .executes(|ctx| Ok(Action::Theme(ThemeAction::Set(string(ctx, "name"))))),
        )
}

fn help() -> Node {
    Command::literal("help")
        .help("Show the help of a command")
        .executes(|ctx| Ok(Action::Help(ctx.commands().overview_page())))
        .then(
            Command::arg("command", CommandInput)
                .help("Command to explain")
                .executes(|ctx| {
                    ctx.commands()
                        .help_page(ctx.source, ctx.get::<String>("command"))
                        .map(Action::Help)
                }),
        )
}
