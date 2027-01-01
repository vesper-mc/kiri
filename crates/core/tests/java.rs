mod common;

use std::{fs, path::Path};

use common::fresh_dir;
use kiri_core::{
    Error,
    instance::Instance,
    java::{
        self, CheckStatus, LEGACY_JAVA_MAJOR_VERSION, LEGACY_RUNTIME_COMPONENT, ResolutionSource,
    },
    paths::Paths,
    registry::instance::InstanceRegistry,
};
use kiri_meta::{loader::Loader, rules::Environment};
use kiri_registry::PersistedRegistry;
use serde_json::json;

const LINUX: Environment = Environment {
    os: "linux",
    arch: "x86_64",
    features: &[],
};
const LINUX_ARM: Environment = Environment {
    os: "linux",
    arch: "arm64",
    features: &[],
};

fn write_version_json(paths: &Paths, version: &str, java_version: Option<(&str, u32)>) {
    let file = paths.version_json(version);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let mut body = json!({ "id": version });
    if let Some((component, major)) = java_version {
        body["javaVersion"] = json!({
            "component": component,
            "majorVersion": major,
        });
    }
    fs::write(file, body.to_string()).unwrap();
}

fn write_index(paths: &Paths, body: &serde_json::Value) {
    let file = paths.runtime_index_cache();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, body.to_string()).unwrap();
}

fn add_instance(paths: &Paths, instance: Instance) -> Instance {
    let mut registry = InstanceRegistry::load(paths).unwrap();
    let name = instance.name.clone();
    registry.add(instance).unwrap();
    registry.entries().get(&name).unwrap().clone()
}

fn write_file(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

#[cfg(unix)]
fn write_java(path: &Path, script_body: &str) {
    use std::os::unix::fs::PermissionsExt;

    write_file(path, &format!("#!/bin/sh\n{script_body}\n"));
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn write_java_version(path: &Path, version: &str, vendor_line: &str) {
    write_java(
        path,
        &format!("echo 'openjdk version \"{version}\"' >&2\necho '{vendor_line}' >&2"),
    );
}

#[test]
fn managed_component_of_extracts_component_and_ignores_outside_paths() {
    let paths = Paths::new(fresh_dir("java-managed-component"));
    let direct = paths.runtime("java-runtime-delta").join("bin/java");
    assert_eq!(
        java::managed_component_of(&paths, &direct),
        Some("java-runtime-delta".to_owned())
    );
    assert_eq!(
        java::managed_component_of(&paths, Path::new("/usr/bin/java")),
        None
    );

    #[cfg(unix)]
    {
        fs::create_dir_all(direct.parent().unwrap()).unwrap();
        fs::write(&direct, "bin").unwrap();
        let alias = paths.root().join("java-link");
        std::os::unix::fs::symlink(&direct, &alias).unwrap();
        assert_eq!(
            java::managed_component_of(&paths, &alias),
            Some("java-runtime-delta".to_owned())
        );
    }
}

#[test]
fn required_for_instance_uses_legacy_default_and_loader_override() {
    let paths = Paths::new(fresh_dir("java-required"));
    write_version_json(&paths, "1.12.2", None);
    let legacy = Instance::new("legacy", "1.12.2");
    let req = java::required_for_instance(&paths, &legacy).unwrap();
    assert_eq!(req.component, LEGACY_RUNTIME_COMPONENT);
    assert_eq!(req.major_version, LEGACY_JAVA_MAJOR_VERSION);

    write_version_json(&paths, "1.20.1", Some(("java-runtime-gamma", 17)));
    let profile = paths
        .loader_profile(kiri_meta::loader::LoaderKind::Fabric, "1.20.1", "0.16.9")
        .unwrap();
    write_file(
        &profile,
        &json!({
            "id": "fabric",
            "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 }
        })
        .to_string(),
    );
    let modded = Instance {
        loader: Some(Loader::fabric("0.16.9")),
        ..Instance::new("modded", "1.20.1")
    };
    let overridden = java::required_for_instance(&paths, &modded).unwrap();
    assert_eq!(overridden.component, "java-runtime-delta");
    assert_eq!(overridden.major_version, 21);

    let missing = Instance::new("absent", "9.9.9");
    assert_eq!(java::required_for_instance(&paths, &missing), None);
}

#[cfg(unix)]
#[tokio::test]
async fn list_with_reports_managed_health_sizes_usage_and_excludes_managed_from_system() {
    let dir = fresh_dir("java-list-with");
    let paths = Paths::new(dir.join("kiri"));
    write_index(
        &paths,
        &json!({
            "linux": {
                "java-runtime-delta": [{
                    "manifest": { "sha1": "aa", "size": 1, "url": "https://example.invalid/delta" },
                    "version": { "name": "21.0.13", "released": "2026-11-30T00:00:00+00:00" }
                }],
                "jre-legacy": [{
                    "manifest": { "sha1": "bb", "size": 1, "url": "https://example.invalid/legacy" },
                    "version": { "name": "8u202", "released": "2019-01-01T00:00:00+00:00" }
                }]
            }
        }),
    );

    let delta_java = paths.runtime("java-runtime-delta").join("bin/java");
    write_java_version(
        &delta_java,
        "21.0.13",
        "OpenJDK Runtime Environment Microsoft-10377968",
    );
    let delta_data = paths.runtime("java-runtime-delta").join("lib/modules");
    write_file(&delta_data, "1234567890");
    std::os::unix::fs::symlink(
        "modules",
        paths.runtime("java-runtime-delta").join("lib/modules.link"),
    )
    .unwrap();
    let expected_delta_size =
        fs::metadata(&delta_java).unwrap().len() + fs::metadata(&delta_data).unwrap().len();

    let broken_java = paths.runtime("jre-legacy").join("bin/java");
    write_java(&broken_java, "exit 1");

    write_version_json(&paths, "1.21.4", Some(("java-runtime-delta", 21)));
    add_instance(&paths, Instance::new("modern", "1.21.4"));

    let sys_root = dir.join("jvm");
    let sys_java = sys_root.join("temurin-17/bin/java");
    write_java_version(
        &sys_java,
        "17.0.12",
        "OpenJDK Runtime Environment Temurin-17.0.12+7",
    );

    let inventory = java::list_with(&paths, &LINUX, None, None, &[sys_root, paths.runtimes()])
        .await
        .unwrap();

    assert_eq!(inventory.managed.len(), 2);
    assert_eq!(inventory.managed[0].component, "java-runtime-delta");
    assert!(inventory.managed[0].healthy);
    assert_eq!(inventory.managed[0].version.as_deref(), Some("21.0.13"));
    assert_eq!(inventory.managed[0].major_version, Some(21));
    assert_eq!(inventory.managed[0].vendor.as_deref(), Some("Microsoft"));
    assert_eq!(inventory.managed[0].size, expected_delta_size);
    assert_eq!(inventory.managed[0].in_use_by, vec!["modern"]);

    assert_eq!(inventory.managed[1].component, "jre-legacy");
    assert!(!inventory.managed[1].healthy);
    assert_eq!(inventory.managed[1].version.as_deref(), Some("8u202"));
    assert_eq!(inventory.managed[1].major_version, Some(8));
    assert!(inventory.managed[1].in_use_by.is_empty());

    assert_eq!(inventory.system.len(), 1);
    assert_eq!(inventory.system[0].executable, sys_java);
    assert_eq!(inventory.system[0].version, "17.0.12");
    assert_eq!(inventory.system[0].major_version, 17);
    assert_eq!(
        inventory.system[0].vendor.as_deref(),
        Some("Eclipse Temurin")
    );
}

#[test]
fn remove_deletes_runtime_and_manifest_and_respects_guards() {
    let paths = Paths::new(fresh_dir("java-remove"));
    assert!(matches!(
        java::remove(&paths, "missing"),
        Err(Error::NotFound {
            what: "Java runtime",
            ..
        })
    ));
    assert!(matches!(
        java::remove(&paths, "../escape"),
        Err(Error::UnsafePath(_))
    ));

    let comp = "java-runtime-delta";
    write_file(&paths.runtime(comp).join("bin/java"), "binary");
    write_file(&paths.runtime_manifest(comp), "{}");

    // Lock guard prevents removal
    let lock = kiri_core::game_lock::hold_runtime(&paths, comp).unwrap();
    assert!(matches!(
        java::remove(&paths, comp),
        Err(Error::RuntimeInUse { .. })
    ));
    drop(lock);

    // Live running instance record prevents removal even without lock
    let run_id = kiri_core::running::RunId::generate();
    let run_lock = kiri_core::running::hold_run_lock(&paths, &run_id).unwrap();
    kiri_core::running::register(
        &paths,
        &kiri_core::running::RunningInstance {
            id: run_id,
            instance_id: kiri_core::instance::InstanceId::parse("inst1").unwrap(),
            instance: "main".to_owned(),
            side: kiri_meta::side::Side::Client,
            client: None,
            pid: 1234,
            pgid: None,
            process: kiri_core::running::StartedProcess::Java,
            background: true,
            started_at: kiri_core::time::unix_seconds(),
            game_directory: paths.root().join("game"),
            output_log: None,
            java_runtime: Some(comp.to_owned()),
        },
    )
    .unwrap();
    assert!(matches!(
        java::remove(&paths, comp),
        Err(Error::RuntimeInUse { .. })
    ));
    drop(run_lock);

    let removed = java::remove(&paths, comp).unwrap();
    assert_eq!(removed.component, comp);
    assert_eq!(removed.size, 6);
    assert!(!paths.runtime(comp).exists());
    assert!(!paths.runtime_manifest(comp).exists());
}

#[test]
fn prune_keeps_used_and_locked_runtimes_and_removes_unused() {
    let paths = Paths::new(fresh_dir("java-prune"));
    for comp in [
        "java-runtime-delta",
        "java-runtime-gamma",
        "java-runtime-beta",
        "jre-legacy",
        "unused-runtime",
    ] {
        write_file(&paths.runtime(comp).join("bin/java"), "java");
    }

    write_version_json(&paths, "1.20.1", Some(("java-runtime-gamma", 17)));
    let profile = paths
        .loader_profile(kiri_meta::loader::LoaderKind::Forge, "1.20.1", "47.3.0")
        .unwrap();
    write_file(
        &profile,
        &json!({
            "id": "forge",
            "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 }
        })
        .to_string(),
    );
    add_instance(
        &paths,
        Instance {
            loader: Some(Loader::forge("47.3.0")),
            ..Instance::new("forge-inst", "1.20.1")
        },
    );
    add_instance(
        &paths,
        Instance {
            java_path: Some(paths.runtime("java-runtime-beta").join("bin/java")),
            ..Instance::new("pinned", "1.20.1")
        },
    );

    let lock = kiri_core::game_lock::hold_runtime(&paths, "jre-legacy").unwrap();
    let unused = java::unused_runtimes(&paths).unwrap();
    assert_eq!(unused.len(), 1);
    assert_eq!(unused[0].component, "unused-runtime");

    let pruned = java::prune(&paths).unwrap();
    assert_eq!(pruned.len(), 1);
    assert_eq!(pruned[0].component, "unused-runtime");
    assert!(paths.runtime("java-runtime-gamma").is_dir());
    assert!(paths.runtime("java-runtime-delta").is_dir());
    assert!(paths.runtime("java-runtime-beta").is_dir());
    assert!(paths.runtime("jre-legacy").is_dir());
    assert!(!paths.runtime("unused-runtime").exists());
    drop(lock);
}

#[cfg(unix)]
#[tokio::test]
async fn check_instance_with_covers_all_resolution_statuses() {
    let dir = fresh_dir("java-check");
    let paths = Paths::new(dir.join("kiri"));
    write_version_json(&paths, "1.21.4", Some(("java-runtime-delta", 21)));
    write_index(
        &paths,
        &json!({
            "linux": {
                "java-runtime-delta": [{
                    "manifest": { "sha1": "aa", "size": 1, "url": "https://example.invalid/delta" },
                    "version": { "name": "21.0.13" }
                }]
            }
        }),
    );

    let java21 = dir.join("custom-21/bin/java");
    write_java_version(&java21, "21.0.5", "OpenJDK Runtime Environment Temurin-21");
    let java17 = dir.join("custom-17/bin/java");
    write_java_version(&java17, "17.0.12", "OpenJDK Runtime Environment Temurin-17");
    let broken = dir.join("broken/bin/java");
    write_java(&broken, "exit 1");

    // Unknown version
    let unknown =
        java::check_instance_with(&paths, &Instance::new("u", "9.9"), &LINUX, None, None, &[])
            .await
            .unwrap();
    assert_eq!(unknown.source, ResolutionSource::UnknownVersion);
    assert_eq!(unknown.status, CheckStatus::NotInstalled);

    // Override OK
    let ok_override = java::check_instance_with(
        &paths,
        &Instance {
            java_path: Some(java21.clone()),
            ..Instance::new("o1", "1.21.4")
        },
        &LINUX,
        None,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(ok_override.source, ResolutionSource::InstanceOverride);
    assert_eq!(ok_override.status, CheckStatus::Ok);
    assert_eq!(ok_override.detected_major_version, Some(21));

    // Override mismatch
    let mismatch_override = java::check_instance_with(
        &paths,
        &Instance {
            java_path: Some(java17.clone()),
            ..Instance::new("o2", "1.21.4")
        },
        &LINUX,
        None,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(mismatch_override.status, CheckStatus::Mismatch);

    // Override missing & non-working
    let missing_override = java::check_instance_with(
        &paths,
        &Instance {
            java_path: Some(dir.join("no-such-java")),
            ..Instance::new("o3", "1.21.4")
        },
        &LINUX,
        None,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(missing_override.status, CheckStatus::Broken);
    assert!(missing_override.note.unwrap().contains("does not exist"));

    let broken_override = java::check_instance_with(
        &paths,
        &Instance {
            java_path: Some(broken),
            ..Instance::new("o4", "1.21.4")
        },
        &LINUX,
        None,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(broken_override.status, CheckStatus::Broken);
    assert!(broken_override.note.unwrap().contains("not a working Java"));

    // Managed not installed with offline fallback
    let not_installed = java::check_instance_with(
        &paths,
        &Instance::new("m1", "1.21.4"),
        &LINUX,
        Some(dir.join("custom-21").as_os_str()),
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(not_installed.status, CheckStatus::NotInstalled);
    assert_eq!(
        not_installed.source,
        ResolutionSource::NotInstalled {
            component: "java-runtime-delta".to_owned()
        }
    );
    assert_eq!(not_installed.offline_fallback.unwrap().executable, java21);

    // Unsupported platform -> system ok, mismatch, missing
    let arm_ok = java::check_instance_with(
        &paths,
        &Instance::new("a1", "1.21.4"),
        &LINUX_ARM,
        Some(dir.join("custom-21").as_os_str()),
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(arm_ok.status, CheckStatus::Ok);
    assert_eq!(
        arm_ok.source,
        ResolutionSource::System {
            source: kiri_core::launch::java::JavaSource::JavaHome
        }
    );

    let arm_mismatch = java::check_instance_with(
        &paths,
        &Instance::new("a2", "1.21.4"),
        &LINUX_ARM,
        Some(dir.join("custom-17").as_os_str()),
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(arm_mismatch.status, CheckStatus::Mismatch);

    let arm_missing = java::check_instance_with(
        &paths,
        &Instance::new("a3", "1.21.4"),
        &LINUX_ARM,
        None,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(arm_missing.status, CheckStatus::Missing);
    assert_eq!(arm_missing.source, ResolutionSource::Missing);

    // Managed broken then healthy
    let managed = paths.runtime("java-runtime-delta").join("bin/java");
    write_java(&managed, "exit 1");
    let managed_broken = java::check_instance_with(
        &paths,
        &Instance::new("m2", "1.21.4"),
        &LINUX,
        None,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(managed_broken.status, CheckStatus::Broken);
    assert!(managed_broken.note.unwrap().contains("java install"));

    write_java_version(&managed, "21.0.13", "OpenJDK Runtime Environment Microsoft");
    let managed_ok = java::check_instance_with(
        &paths,
        &Instance::new("m3", "1.21.4"),
        &LINUX,
        None,
        None,
        &[],
    )
    .await
    .unwrap();
    assert_eq!(managed_ok.status, CheckStatus::Ok);
    assert_eq!(
        managed_ok.source,
        ResolutionSource::Managed {
            component: "java-runtime-delta".to_owned()
        }
    );
    assert_eq!(managed_ok.detected_version.as_deref(), Some("21.0.13"));
}
