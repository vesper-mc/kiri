use std::io;

use kiri_core::Error;

pub fn describe(error: &anyhow::Error) -> String {
    if let Some(core) = error.downcast_ref::<Error>() {
        return describe_core(core, error);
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
        Error::Http { url, source } => describe_http(url, source),
        Error::Io { path, source } => match source.kind() {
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
        },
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
        Error::HashMismatch { path } => format!(
            "downloaded file is corrupted: {}\ntry running the command again",
            path.display()
        ),
        _ => format!("{error:#}"),
    }
}

fn describe_http(url: &str, source: &kiri_core::http::Error) -> String {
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
