use std::{io, path::Path};

use kiri_core::Error;

pub fn describe(error: &anyhow::Error) -> String {
    if let Some(core) = error.downcast_ref::<Error>() {
        return describe_core(core, error);
    }

    if let Some(net) = error.downcast_ref::<kiri_net::Error>() {
        return describe_net(net, error);
    }

    if let Some(auth) = error.downcast_ref::<kiri_auth::Error>() {
        return describe_auth(auth, error);
    }

    if let Some(loader) = error.downcast_ref::<kiri_loader::Error>() {
        return describe_loader(loader, error);
    }

    if let Some(mods) = error.downcast_ref::<kiri_mods::Error>() {
        return describe_mods(mods, error);
    }

    let rendered = format!("{error:#}");
    if rendered.starts_with("cannot start ")
        && error
            .root_cause()
            .downcast_ref::<io::Error>()
            .is_some_and(|source| {
                matches!(
                    source.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::PermissionDenied
                )
            })
    {
        return format!("{rendered}\ncheck the Java path with `instance edit <name> java <path>`");
    }

    rendered
}

fn describe_core(core: &Error, error: &anyhow::Error) -> String {
    match core {
        Error::Net(net) => describe_net(net, error),
        Error::Auth(auth) => describe_auth(auth, error),
        Error::Loader(loader) => describe_loader(loader, error),
        Error::Io { path, source } => describe_io(path, source),
        Error::JavaNotFound => {
            "no working Java found\ninstall Java, set JAVA_HOME, or set a path with `instance edit <name> java <path>`"
                .to_owned()
        }
        Error::RuntimeUnavailable {
            component,
            os,
            arch,
        } => format!(
            "no Mojang Java runtime ({component}) for {os} {arch}\ninstall a matching system Java or set one with `instance edit <name> java <path>`"
        ),
        Error::NotInstalled { what, name } => format!(
            "{what} is not installed locally: {name}\nlaunch once without --offline to download it"
        ),
        _ => format!("{error:#}"),
    }
}

fn describe_net(net: &kiri_net::Error, error: &anyhow::Error) -> String {
    match net {
        kiri_net::Error::Http { url, source } => describe_http(url, source),
        kiri_net::Error::Io { path, source } => describe_io(path, source),
        kiri_net::Error::HashMismatch { path } => format!(
            "downloaded file is corrupted: {}\ntry running the command again",
            path.display()
        ),
        kiri_net::Error::MissingFile { path } => format!(
            "required file is missing: {}\nlaunch once without --offline to download it",
            path.display()
        ),
        _ => format!("{error:#}"),
    }
}

fn describe_auth(auth: &kiri_auth::Error, error: &anyhow::Error) -> String {
    match auth {
        kiri_auth::Error::Http { url, source } => describe_http(url, source),
        kiri_auth::Error::Io { path, source } => describe_io(path, source),
        _ => format!("{error:#}"),
    }
}

fn describe_loader(loader: &kiri_loader::Error, error: &anyhow::Error) -> String {
    match loader {
        kiri_loader::Error::Net(net) => describe_net(net, error),
        kiri_loader::Error::Io { path, source } => describe_io(path, source),
        kiri_loader::Error::NotInstalled {
            loader,
            game_version,
            loader_version,
        } => format!(
            "{loader} {loader_version} for Minecraft {game_version} is not installed locally\nlaunch once without --offline to download it"
        ),
        _ => format!("{error:#}"),
    }
}

fn describe_mods(mods: &kiri_mods::Error, error: &anyhow::Error) -> String {
    match mods {
        kiri_mods::Error::Net(net) => describe_net(net, error),
        kiri_mods::Error::Io { path, source } => describe_io(path, source),
        kiri_mods::Error::Http { url, source } => describe_http(url, source),
        kiri_mods::Error::VanillaInstance { instance } => format!(
            "instance {instance} is vanilla and has no mod loader\nset one with `instance edit {instance} loader <fabric|forge|quilt|neoforge>`"
        ),
        kiri_mods::Error::ModsUnsupported { instance, loader } => format!(
            "instance {instance} runs {loader} and uses plugins, not mods\nuse `plugin` instead"
        ),
        kiri_mods::Error::PluginsUnsupported { instance, .. } => format!(
            "{error:#}\ncreate a Paper server with `instance add-server {instance} <version> paper`"
        ),
        _ => format!("{error:#}"),
    }
}

fn describe_io(path: &Path, source: &io::Error) -> String {
    match source.kind() {
        io::ErrorKind::PermissionDenied => {
            format!(
                "permission denied: {}\ncheck the file permissions for this path",
                path.display()
            )
        }
        io::ErrorKind::NotFound => format!("file or directory not found: {}", path.display()),
        io::ErrorKind::StorageFull => format!(
            "not enough disk space while writing {}\nfree up some disk space and try again",
            path.display()
        ),
        _ => format!("disk error at {}: {source}", path.display()),
    }
}

fn describe_http(url: &str, source: &kiri_net::http::Error) -> String {
    if source.is_timeout() {
        return format!("request to {url} timed out\ncheck your internet connection and try again");
    }

    if source.is_connect() {
        return format!(
            "could not reach {url}: connection failed\ncheck your internet connection and try again"
        );
    }

    if let Some(status) = source.status() {
        return format!(
            "server returned {status} for {url}\nthe remote service may be down or the requested file may be missing"
        );
    }

    format!("network error for {url}: {source}\ncheck your internet connection and try again")
}
