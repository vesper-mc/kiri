use std::{
    cmp::Reverse,
    collections::HashSet,
    env,
    ffi::OsStr,
    fs,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use directories::BaseDirs;
use kiri_meta::runtime::parse_version_major;
use serde::Serialize;
use tokio::{process::Command, task::JoinSet, time::timeout};

use crate::error::{Error, Result};

const PROBE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum JavaSource {
    JavaHome,
    Path,
    System,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Java {
    pub executable: PathBuf,
    pub version: String,
    pub major_version: u32,
    pub vendor: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JavaCandidate {
    pub executable: PathBuf,
    pub source: JavaSource,
}

/// Extracts the quoted version token from `java -version`, e.g. `"1.8.0_292"` or `"21.0.5"`.
pub fn parse_version(version_output: &str) -> Option<&str> {
    let version = version_output.split('"').nth(1)?;
    parse_version_major(version).map(|_| version)
}

/// Reads the major version from the `java -version` banner: `"1.8.0_292"` is 8, `"17.0.1"` is 17.
pub fn parse_major_version(version_output: &str) -> Option<u32> {
    parse_version(version_output).and_then(parse_version_major)
}

pub fn parse_vendor(version_output: &str) -> Option<String> {
    let lower = version_output.to_ascii_lowercase();
    let vendor =
        if lower.contains("temurin") || lower.contains("eclipse") || lower.contains("adoptopenjdk")
        {
            "Eclipse Temurin"
        } else if lower.contains("microsoft") {
            "Microsoft"
        } else if lower.contains("corretto") {
            "Amazon Corretto"
        } else if lower.contains("zulu") || lower.contains("azul") {
            "Azul Zulu"
        } else if lower.contains("graalvm") {
            "GraalVM"
        } else if lower.contains("liberica") || lower.contains("bellsoft") {
            "BellSoft Liberica"
        } else if lower.contains("semeru") || lower.contains("openj9") || lower.contains("ibm") {
            "IBM Semeru"
        } else if lower.contains("sapmachine") {
            "SapMachine"
        } else if lower.contains("jetbrains") {
            "JetBrains"
        } else if lower.contains("java(tm) se") || lower.contains("java hotspot") {
            "Oracle"
        } else if lower.contains("openjdk") {
            "OpenJDK"
        } else {
            return None;
        };
    Some(vendor.to_owned())
}

pub fn system_jvm_roots() -> Vec<PathBuf> {
    let home = BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf());
    #[cfg(target_os = "linux")]
    {
        let mut roots = vec![
            PathBuf::from("/usr/lib/jvm"),
            PathBuf::from("/usr/lib64/jvm"),
            PathBuf::from("/usr/java"),
            PathBuf::from("/opt/java"),
            PathBuf::from("/opt/jdk"),
        ];
        if let Some(home) = home {
            roots.extend([
                home.join(".sdkman/candidates/java"),
                home.join(".jdks"),
                home.join(".local/share/mise/installs/java"),
                home.join(".asdf/installs/java"),
            ]);
        }
        roots
    }
    #[cfg(target_os = "macos")]
    {
        let mut roots = vec![
            PathBuf::from("/Library/Java/JavaVirtualMachines"),
            PathBuf::from("/opt/homebrew/opt"),
            PathBuf::from("/usr/local/opt"),
        ];
        if let Some(home) = home {
            roots.extend([
                home.join("Library/Java/JavaVirtualMachines"),
                home.join(".sdkman/candidates/java"),
                home.join(".jdks"),
            ]);
        }
        roots
    }
    #[cfg(windows)]
    {
        let mut roots = Vec::new();
        if let Some(program_files) = env::var_os("ProgramFiles") {
            let base = PathBuf::from(program_files);
            roots.extend([
                base.join("Java"),
                base.join("Eclipse Adoptium"),
                base.join("AdoptOpenJDK"),
                base.join("Microsoft"),
                base.join("Zulu"),
                base.join("Amazon Corretto"),
                base.join("BellSoft"),
                base.join("Semeru"),
            ]);
        }
        if let Some(program_files_x86) = env::var_os("ProgramFiles(x86)") {
            roots.push(PathBuf::from(program_files_x86).join("Java"));
        }
        if let Some(home) = home {
            roots.push(home.join(".jdks"));
        }
        if let Some(local_app_data) = env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(local_app_data).join("Programs/Eclipse Adoptium"));
        }
        roots
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    {
        let _ = home;
        Vec::new()
    }
}

/// Scans `JAVA_HOME`, `PATH`, and `system_roots` without spawning `java -version`.
pub fn discover_candidates(
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
    system_roots: &[PathBuf],
    exclude_root: Option<&Path>,
) -> Vec<JavaCandidate> {
    let exclude_canonical = exclude_root.and_then(|root| fs::canonicalize(root).ok());
    let mut seen = HashSet::new();
    let mut candidates = Vec::new();
    let mut record = |candidate: PathBuf, source: JavaSource| {
        if !candidate.is_file() {
            return;
        }

        let canonical = fs::canonicalize(&candidate).ok();
        if let Some(exclude) = exclude_root {
            let direct_hit = candidate.starts_with(exclude);
            let canonical_hit = canonical
                .as_ref()
                .zip(exclude_canonical.as_ref())
                .is_some_and(|(resolved, excluded)| resolved.starts_with(excluded));
            if direct_hit || canonical_hit {
                return;
            }
        }

        let key = canonical.clone().unwrap_or_else(|| candidate.clone());
        if !seen.insert(key) {
            return;
        }

        let is_symlink =
            fs::symlink_metadata(&candidate).is_ok_and(|meta| meta.file_type().is_symlink());
        let executable = match (is_symlink, canonical) {
            (true, Some(resolved)) => resolved,
            _ => candidate,
        };
        candidates.push(JavaCandidate { executable, source });
    };

    let exe_name = format!("java{}", env::consts::EXE_SUFFIX);
    if let Some(home) = java_home {
        record(
            Path::new(home).join("bin").join(&exe_name),
            JavaSource::JavaHome,
        );
    }

    if let Some(path) = path {
        for directory in
            env::split_paths(path).filter(|directory| !directory.as_os_str().is_empty())
        {
            record(directory.join(&exe_name), JavaSource::Path);
        }
    }

    for root in system_roots {
        for child in sorted_child_dirs(root) {
            if let Some(executable) = jvm_executable(&child, &exe_name) {
                record(executable, JavaSource::System);
            }
        }
    }

    candidates
}

pub async fn detect_in(
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
    system_roots: &[PathBuf],
    exclude_root: Option<&Path>,
) -> Vec<(Java, JavaSource)> {
    let candidates = discover_candidates(java_home, path, system_roots, exclude_root);
    let mut probing = JoinSet::new();
    for (index, candidate) in candidates.into_iter().enumerate() {
        probing.spawn(async move {
            let java = probe(&candidate.executable).await?;
            Some((index, java, candidate.source))
        });
    }

    let mut found = Vec::new();
    while let Some(joined) = probing.join_next().await {
        if let Ok(Some((_, java, source))) = joined {
            found.push((java, source));
        }
    }

    found.sort_by(|(left, left_source), (right, right_source)| {
        (Reverse(left.major_version), left_source, &left.executable).cmp(&(
            Reverse(right.major_version),
            right_source,
            &right.executable,
        ))
    });
    found
}

/// Checks JAVA_HOME then PATH; falls back to the first working Java with a warning if none matches.
pub async fn find(
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
    required_major_version: u32,
) -> Result<Java> {
    find_in(java_home, path, &[], required_major_version).await
}

/// Checks JAVA_HOME, PATH, and `system_roots`; falls back to the first working Java with a warning if none matches.
pub async fn find_in(
    java_home: Option<&OsStr>,
    path: Option<&OsStr>,
    system_roots: &[PathBuf],
    required_major_version: u32,
) -> Result<Java> {
    let mut first_working = None;
    for candidate in discover_candidates(java_home, path, system_roots, None) {
        let Some(java) = probe(&candidate.executable).await else {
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

pub async fn probe(executable: &Path) -> Option<Java> {
    let command = Command::new(executable)
        .arg("-version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .output();
    let output = timeout(PROBE_TIMEOUT, command)
        .await
        .inspect_err(|_| tracing::debug!("timed out running {} -version", executable.display()))
        .ok()?
        .inspect_err(|error| tracing::debug!(%error, "cannot run {}", executable.display()))
        .ok()?;
    if !output.status.success() {
        tracing::debug!("{} is not a working Java", executable.display());
        return None;
    }

    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let (version, banner) = if let Some(version) = parse_version(&stderr) {
        (version, stderr.as_ref())
    } else if let Some(version) = parse_version(&stdout) {
        (version, stdout.as_ref())
    } else {
        tracing::debug!("{} is not a working Java", executable.display());
        return None;
    };

    let major_version = parse_version_major(version)?;
    Some(Java {
        executable: executable.to_path_buf(),
        version: version.to_owned(),
        major_version,
        vendor: parse_vendor(banner),
    })
}

fn sorted_child_dirs(root: &Path) -> Vec<PathBuf> {
    let Ok(listing) = fs::read_dir(root) else {
        return Vec::new();
    };

    let mut children: Vec<(bool, PathBuf)> = listing
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let file_type = entry.file_type().ok()?;
            let path = entry.path();
            if !file_type.is_dir() && !(file_type.is_symlink() && path.is_dir()) {
                return None;
            }
            Some((file_type.is_symlink(), path))
        })
        .collect();
    children.sort_by(|(left_link, left_path), (right_link, right_path)| {
        (left_link, left_path).cmp(&(right_link, right_path))
    });
    children.into_iter().map(|(_, path)| path).collect()
}

fn jvm_executable(dir: &Path, exe_name: &str) -> Option<PathBuf> {
    let layouts = [
        dir.join("Contents/Home/bin").join(exe_name),
        dir.join("libexec/openjdk.jdk/Contents/Home/bin")
            .join(exe_name),
        dir.join("bin").join(exe_name),
        dir.join("jre/bin").join(exe_name),
    ];
    layouts.into_iter().find(|candidate| candidate.is_file())
}
