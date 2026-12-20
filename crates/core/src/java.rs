use std::{
    env,
    ffi::OsStr,
    path::{Path, PathBuf},
    process::Stdio,
};

use tokio::process::Command;

use crate::error::{Error, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Java {
    pub executable: PathBuf,
    pub major_version: u32,
}

/// Reads the major version from the `java -version` banner: `"1.8.0_292"` is 8, `"17.0.1"` is 17.
pub fn parse_major_version(version_output: &str) -> Option<u32> {
    let mut parts = version_output
        .split('"')
        .nth(1)?
        .split(['.', '-', '_', '+']);
    let first = parts.next()?.parse().ok()?;
    match first {
        1 => parts.next()?.parse().ok(),
        _ => Some(first),
    }
}

/// Tries `JAVA_HOME/bin/java`, then every `PATH` entry in order; the first working Java with
/// the required major version wins, otherwise the first working one is used and a warning is logged.
pub async fn find(
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
    required_major_version: u32,
) -> Result<Java> {
    let mut first_working = None;
    for executable in candidates(java_home, path) {
        let Some(java) = probe(&executable).await else {
            continue;
        };
        tracing::debug!(
            "found Java {} at {}",
            java.major_version,
            java.executable.display()
        );
        if java.major_version == required_major_version {
            return Ok(java);
        }

        first_working.get_or_insert(java);
    }

    let java = first_working.ok_or(Error::JavaNotFound)?;
    tracing::warn!(
        "using Java {} at {} but Java {required_major_version} is required",
        java.major_version,
        java.executable.display(),
    );
    Ok(java)
}

fn candidates<'a>(
    java_home: Option<&'a OsStr>,
    path: Option<&'a OsStr>,
) -> impl Iterator<Item = PathBuf> + 'a {
    let file_name = format!("java{}", env::consts::EXE_SUFFIX);
    let home_bin = java_home.map(|home| Path::new(home).join("bin"));
    home_bin
        .into_iter()
        .chain(
            path.into_iter()
                .flat_map(env::split_paths)
                .filter(|directory| !directory.as_os_str().is_empty()),
        )
        .map(move |directory| directory.join(&file_name))
}

async fn probe(executable: &Path) -> Option<Java> {
    let output = Command::new(executable)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .inspect_err(|error| tracing::debug!(%error, "cannot run {}", executable.display()))
        .ok()?;
    let major_version = output
        .status
        .success()
        .then(|| parse_major_version(&String::from_utf8_lossy(&output.stderr)))
        .flatten();
    if major_version.is_none() {
        tracing::debug!("{} is not a working Java", executable.display());
    }

    Some(Java {
        executable: executable.to_path_buf(),
        major_version: major_version?,
    })
}
