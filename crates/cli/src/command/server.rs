use anyhow::Result;
use kiri_command::{Command, Suggestion, Word};
use kiri_core::{
    game_lock::require_stopped,
    registry::instance::InstanceRegistry,
    server::{self, Server},
};

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, ServerAction},
        instance_argument, print_listing,
        registry::find,
        string,
    },
    context::Context,
    theme::Style,
};

pub fn execute(context: &Context, action: ServerAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let paths = context.paths();
    match action {
        ServerAction::List { instance } => {
            let rows: Vec<Vec<String>> =
                server::list(&paths.instance_servers(&find(&instances, &instance)?.id))?
                    .into_iter()
                    .map(|server| vec![server.name, server.address])
                    .collect();
            print_listing(&rows, "no servers", &theme)?;
        }
        ServerAction::Add {
            instance,
            name,
            address,
        } => {
            let stored = find(&instances, &instance)?;
            let _stopped = require_stopped(paths, stored)?;
            let added = Server { name, address };
            server::add(&paths.instance_servers(&stored.id), &added)?;
            println!(
                "{} {} {}",
                style.info("added server"),
                style.accent(&added.name),
                style.muted(&added.address),
            );
        }
        ServerAction::Remove { instance, name } => {
            let stored = find(&instances, &instance)?;
            let _stopped = require_stopped(paths, stored)?;
            server::remove(&paths.instance_servers(&stored.id), &name)?;
            println!(
                "{} {}",
                style.warning("removed server"),
                style.accent(&name)
            );
        }
    }

    Ok(())
}

fn server_names() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .and_then(|instance| {
                server::list(&ctx.source.paths.instance_servers(&instance.id)).ok()
            })
            .unwrap_or_default()
            .into_iter()
            .map(|server| Suggestion::described(server.name, server.address))
            .collect()
    })
}

pub(crate) fn command() -> Node {
    Command::literal("server")
        .alias("servers")
        .help("Manage the multiplayer server list of an instance")
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List the servers")
                .then(instance_argument().executes(|ctx| {
                    Ok(Action::Server(ServerAction::List {
                        instance: string(ctx, "instance"),
                    }))
                })),
        )
        .then(
            Command::literal("add").help("Add a server").then(
                instance_argument().then(
                    Command::arg("name", Word::new())
                        .help("Name shown in the game")
                        .then(
                            Command::arg("address", Word::new())
                                .help("Host name, optionally with :port")
                                .executes(|ctx| {
                                    Ok(Action::Server(ServerAction::Add {
                                        instance: string(ctx, "instance"),
                                        name: string(ctx, "name"),
                                        address: string(ctx, "address"),
                                    }))
                                }),
                        ),
                ),
            ),
        )
        .then(
            Command::literal("remove")
                .alias("rm")
                .alias("del")
                .help("Remove a server")
                .then(
                    instance_argument().then(
                        Command::arg("name", server_names())
                            .help("Name shown in the game")
                            .executes(|ctx| {
                                Ok(Action::Server(ServerAction::Remove {
                                    instance: string(ctx, "instance"),
                                    name: string(ctx, "name"),
                                }))
                            }),
                    ),
                ),
        )
}
