use std::path::Path;

use anyhow::{Result, bail};
use kiri_command::{Command, Suggestion};
use kiri_core::registry::instance::InstanceRegistry;
use serde::Serialize;

use crate::{
    command::{
        Ctx, Node, Words,
        action::{Action, ConfigFileAction},
        instance_argument, open, print_listing,
        registry::find,
        string,
    },
    context::Context,
    ui::json::{self, path_string},
};

#[derive(Serialize)]
struct ConfigEditJson<'a> {
    instance: &'a str,
    file: &'a str,
    path: String,
}

pub async fn execute(context: &Context, action: ConfigFileAction) -> Result<()> {
    let instances = InstanceRegistry::load(context.paths())?;
    let is_json = context.is_json();
    match action {
        ConfigFileAction::List { instance } => {
            let stored = find(&instances, &instance)?;
            let files = config_files(&context.paths().instance_game_dir(&stored.id).join("config"));
            if is_json {
                return json::print(&files);
            }

            let rows: Vec<Vec<String>> = files.into_iter().map(|file| vec![file]).collect();
            print_listing(&rows, "no config files", &context.theme().current())?;
        }
        ConfigFileAction::Edit { instance, file } => {
            let stored = find(&instances, &instance)?;
            let directory = context.paths().instance_game_dir(&stored.id).join("config");
            let path = kiri_fs::safe_join(&directory, &file)?;
            if !path.is_file() {
                bail!("config file not found: {file}");
            }

            open::edit(&path).await?;
            if is_json {
                return json::print(&ConfigEditJson {
                    instance: &stored.name,
                    file: &file,
                    path: path_string(&path),
                });
            }
        }
    }

    Ok(())
}

pub fn config_files(directory: &Path) -> Vec<String> {
    let mut files = Vec::new();
    collect(directory, "", &mut files);
    files.sort_unstable();
    files
}

fn collect(directory: &Path, prefix: &str, files: &mut Vec<String>) {
    let Ok(listing) = directory.read_dir() else {
        return;
    };
    for entry in listing.flatten() {
        let (Ok(name), Ok(file_type)) = (entry.file_name().into_string(), entry.file_type()) else {
            continue;
        };
        let relative = format!("{prefix}{name}");
        if file_type.is_dir() {
            collect(&entry.path(), &format!("{relative}/"), files);
        } else {
            files.push(relative);
        }
    }
}

fn config_file_names() -> Words {
    Words::new().suggests(|ctx: Ctx| {
        ctx.source
            .instance(ctx.get::<String>("instance"))
            .map(|instance| {
                ctx.source
                    .paths
                    .instance_game_dir(&instance.id)
                    .join("config")
            })
            .map(|directory| config_files(&directory))
            .unwrap_or_default()
            .into_iter()
            .map(Suggestion::new)
            .collect()
    })
}

pub(crate) fn command() -> Node {
    Command::literal("config")
        .alias("configs")
        .help("Edit the mod configs of an instance")
        .then(
            Command::literal("list")
                .alias("ls")
                .help("List the config files")
                .then(instance_argument().executes(|ctx| {
                    Ok(Action::ConfigFile(ConfigFileAction::List {
                        instance: string(ctx, "instance"),
                    }))
                })),
        )
        .then(
            Command::literal("edit")
                .help("Open a config file in $VISUAL or $EDITOR")
                .then(
                    instance_argument().then(
                        Command::arg("file", config_file_names())
                            .help("Path below the config directory")
                            .executes(|ctx| {
                                Ok(Action::ConfigFile(ConfigFileAction::Edit {
                                    instance: string(ctx, "instance"),
                                    file: string(ctx, "file"),
                                }))
                            }),
                    ),
                ),
        )
}
