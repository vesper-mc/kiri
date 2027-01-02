use anyhow::{Result, anyhow, bail};
use kiri_app::App;
use kiri_command::{Command, Suggestion, Word};
use kiri_core::{
    other_launcher::{ForeignInstance, OtherLauncher},
    registry::instance::InstanceRegistry,
};
use kiri_meta::loader::Loader;
use kiri_registry::nameable::compare_names;
use serde::Serialize;

use crate::{
    app,
    command::{
        Ctx, Node, Words,
        action::{Action, InstanceAction},
        content::{AdoptedContentJson, adopt_unmanaged},
        instance::InstanceJson,
        listed::loader_name,
        print_listing, string,
    },
    context::Context,
    theme::Style,
    ui::json::{self, path_string},
};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ForeignInstanceJson<'a> {
    name: &'a str,
    version: &'a str,
    loader: Option<&'a Loader>,
    game_directory: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ImportFromJson {
    instance: InstanceJson,
    adopted: Vec<AdoptedContentJson>,
}

pub async fn import(
    context: &Context,
    registry: InstanceRegistry,
    launcher: OtherLauncher,
    instance: Option<&str>,
    name: Option<String>,
) -> Result<()> {
    let found = instances(launcher)?;
    let theme = context.theme().current();
    let Some(wanted) = instance else {
        if context.is_json() {
            let items: Vec<ForeignInstanceJson<'_>> = found
                .iter()
                .map(|foreign| ForeignInstanceJson {
                    name: &foreign.name,
                    version: &foreign.version,
                    loader: foreign.loader.as_ref(),
                    game_directory: path_string(&foreign.game_dir),
                })
                .collect();
            return json::print(&items);
        }

        let rows: Vec<Vec<String>> = found
            .into_iter()
            .map(|foreign| {
                vec![
                    foreign.name,
                    foreign.version,
                    loader_name(foreign.loader.as_ref()),
                ]
            })
            .collect();
        print_listing(&rows, "no instances found", &theme)?;
        return Ok(());
    };

    let mut matching = found
        .into_iter()
        .filter(|foreign| compare_names(&foreign.name, wanted).is_eq());
    let foreign = matching
        .next()
        .ok_or_else(|| anyhow!("instance not found in the other launcher: {wanted}"))?;
    if matching.next().is_some() {
        bail!("the other launcher has several instances named {wanted}; rename one there first");
    }

    let name = name.unwrap_or_else(|| foreign.name.trim().to_owned());
    let foreign_import = async |app: App<'_>| app.import_foreign(registry, foreign, name).await;
    let imported = app::run(context, context.status_output(), foreign_import).await?;
    if !context.is_json() {
        let style = Style::stdout(&theme);
        println!(
            "{} {} {}",
            style.info("imported instance"),
            style.accent(&imported.name),
            style.muted(&format!(
                "({}, {})",
                imported.version,
                loader_name(imported.loader.as_ref())
            )),
        );
    }

    let adopted = adopt_unmanaged(context, &imported.id, imported.side).await?;
    if context.is_json() {
        return json::print(&ImportFromJson {
            instance: InstanceJson::from_instance(&imported, context.paths()),
            adopted,
        });
    }

    Ok(())
}

fn instances(launcher: OtherLauncher) -> kiri_core::Result<Vec<ForeignInstance>> {
    launcher
        .default_locations()
        .iter()
        .map(|location| launcher.instances(location))
        .collect::<kiri_core::Result<Vec<_>>>()
        .map(|found| found.into_iter().flatten().collect())
}

fn foreign_names(launcher: OtherLauncher) -> Words {
    Words::new().suggests(move |_: Ctx| {
        instances(launcher)
            .unwrap_or_default()
            .into_iter()
            .map(|foreign| Suggestion::described(foreign.name, foreign.version))
            .collect()
    })
}

pub(crate) fn command() -> Node {
    Command::literal("import-from")
        .help("Copy instances from another launcher")
        .then(launcher_command(
            "official",
            OtherLauncher::Official,
            "Profiles of the official launcher",
        ))
        .then(launcher_command(
            "prism",
            OtherLauncher::Prism,
            "Instances of Prism Launcher",
        ))
}

fn launcher_command(name: &str, launcher: OtherLauncher, help: &str) -> Node {
    let importing = move |instance, name| {
        Action::Instance(InstanceAction::ImportFrom {
            launcher,
            instance,
            name,
        })
    };
    Command::literal(name)
        .help(help)
        .executes(move |_| Ok(importing(None, None)))
        .then(
            Command::arg("instance", foreign_names(launcher))
                .help("Instance to copy")
                .executes(move |ctx| Ok(importing(Some(string(ctx, "instance")), None)))
                .then(
                    Command::arg("name", Word::new())
                        .help("Optional name for the copy")
                        .executes(move |ctx| {
                            Ok(importing(
                                Some(string(ctx, "instance")),
                                Some(string(ctx, "name")),
                            ))
                        }),
                ),
        )
}
