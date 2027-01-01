use anyhow::{Result, bail};
use kiri_command::{Command, Suggestion};
use kiri_core::{client, registry::instance::InstanceRegistry};
use serde::Serialize;

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, ClientAction},
        confirm::confirm,
        instance_argument, print_listing,
        registry::{find, yes_flag},
        string,
    },
    context::Context,
    theme::Style,
    ui::json::{self, path_string},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ClientJson {
    name: String,
    game_directory: String,
}

#[derive(Serialize)]
struct ClientRemovedJson<'a> {
    instance: &'a str,
    removed: &'a str,
}

pub fn execute(context: &Context, action: ClientAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let theme = context.theme().current();
    let style = Style::stdout(&theme);
    let paths = context.paths();
    let is_json = context.is_json();
    match action {
        ClientAction::List { instance } => {
            let stored = find(&instances, &instance)?;
            let clients = client::list(paths, &stored.id)?;
            if is_json {
                let items: Vec<ClientJson> = clients
                    .into_iter()
                    .map(|name| {
                        let game_directory = paths.instance_client_dir(&stored.id, &name)?;
                        Ok(ClientJson {
                            name,
                            game_directory: path_string(&game_directory),
                        })
                    })
                    .collect::<kiri_core::Result<Vec<_>>>()?;
                return json::print(&items);
            }

            let rows: Vec<Vec<String>> = clients.into_iter().map(|name| vec![name]).collect();
            print_listing(&rows, "no clients", &theme)?;
        }
        ClientAction::Remove {
            instance,
            client: client_name,
            yes,
        } => {
            let stored = find(&instances, &instance)?;
            client::directory(paths, &stored.id, &client_name)?;
            let question = format!("Remove client {client_name} from {}?", stored.name);
            if !yes && !confirm(&question, &theme)? {
                bail!("not removed");
            }

            client::remove(paths, stored, &client_name)?;
            if is_json {
                return json::print(&ClientRemovedJson {
                    instance: &stored.name,
                    removed: &client_name,
                });
            }

            println!(
                "{} {}",
                style.warning("removed client"),
                style.accent(&client_name),
            );
        }
    }

    Ok(())
}

pub(crate) fn client_names() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .and_then(|instance| client::list(&ctx.source.paths, &instance.id).ok())
            .unwrap_or_default()
            .into_iter()
            .map(Suggestion::new)
            .collect()
    })
}

pub(crate) fn command() -> Node {
    let removing = |ctx: Ctx, yes| {
        Action::Client(ClientAction::Remove {
            instance: string(ctx, "instance"),
            client: string(ctx, "client"),
            yes,
        })
    };
    Command::literal("client")
        .alias("clients")
        .help("Manage the isolated clients of an instance")
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List the isolated clients of an instance")
                .then(instance_argument().executes(|ctx| {
                    Ok(Action::Client(ClientAction::List {
                        instance: string(ctx, "instance"),
                    }))
                })),
        )
        .then(
            Command::literal("remove")
                .alias("rm")
                .alias("del")
                .help("Remove the directory of an isolated client")
                .then(
                    instance_argument().then(
                        Command::arg("client", client_names())
                            .help("Client name")
                            .executes(move |ctx| Ok(removing(ctx, false)))
                            .then(yes_flag(move |ctx| removing(ctx, true))),
                    ),
                ),
        )
}
