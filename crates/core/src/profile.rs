use kiri_meta::{
    profile::VersionProfile,
    version::{Argument, Arguments, Version},
};

use crate::launch::LEGACY_JVM_ARGUMENTS;

pub fn merge(base: &Version, profile: &VersionProfile) -> Version {
    let mut libraries = profile.libraries.clone();
    libraries.extend(base.libraries.iter().cloned());

    let (arguments, minecraft_arguments) = merge_arguments(base, profile);
    Version {
        id: base.id.clone(),
        kind: base.kind,
        main_class: profile
            .main_class
            .clone()
            .unwrap_or_else(|| base.main_class.clone()),
        asset_index: base.asset_index.clone(),
        assets: base.assets.clone(),
        downloads: base.downloads.clone(),
        libraries,
        arguments,
        minecraft_arguments,
        java_version: profile
            .java_version
            .clone()
            .or_else(|| base.java_version.clone()),
        logging: profile.logging.clone().or_else(|| base.logging.clone()),
    }
}

fn merge_arguments(
    base: &Version,
    profile: &VersionProfile,
) -> (Option<Arguments>, Option<String>) {
    match (&base.arguments, &profile.arguments) {
        (Some(base_args), Some(profile_args)) => {
            let mut game = base_args.game.clone();
            game.extend(profile_args.game.iter().cloned());
            let mut jvm = base_args.jvm.clone();
            jvm.extend(profile_args.jvm.iter().cloned());
            (Some(Arguments { game, jvm }), None)
        }
        (None, Some(profile_args)) => {
            let mut game: Vec<Argument> = base
                .minecraft_arguments
                .as_deref()
                .map(|legacy| {
                    legacy
                        .split_whitespace()
                        .map(|token| Argument::Plain(token.to_owned()))
                        .collect()
                })
                .unwrap_or_default();
            game.extend(profile_args.game.iter().cloned());
            let mut jvm: Vec<Argument> = LEGACY_JVM_ARGUMENTS
                .iter()
                .map(|argument| Argument::Plain((*argument).to_owned()))
                .collect();
            jvm.extend(profile_args.jvm.iter().cloned());
            (Some(Arguments { game, jvm }), None)
        }
        (Some(base_args), None) => (Some(base_args.clone()), None),
        (None, None) => (
            None,
            profile
                .minecraft_arguments
                .clone()
                .or_else(|| base.minecraft_arguments.clone()),
        ),
    }
}
