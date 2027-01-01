use std::{fs, path::Path};

use kiri_core::install::runtime::platform_name;
use kiri_meta::rules::Environment;
use serde_json::{Value, json};

use crate::common::{
    data_home_with_installable_version, data_home_with_manifest, kiri_in, serve_in_background,
    sha1_hex, stderr, stdout,
};

#[cfg(unix)]
fn write_fake_java(path: &Path, version: &str, vendor: &str) {
    use std::os::unix::fs::PermissionsExt;

    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(
        path,
        format!("#!/bin/sh\necho 'openjdk version \"{version}\"' >&2\necho '{vendor}' >&2\n"),
    )
    .unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

#[cfg(unix)]
fn seed_runtime_index(data_home: &Path, java_body: &'static str) -> Option<&'static str> {
    let platform = platform_name(&Environment::host())?;
    let exe_rel = if cfg!(windows) {
        "bin/java.exe"
    } else if cfg!(target_os = "macos") {
        "jre.bundle/Contents/Home/bin/java"
    } else {
        "bin/java"
    };
    let manifest_body = json!({
        "files": {
            exe_rel: {
                "type": "file",
                "executable": true,
                "downloads": {
                    "raw": {
                        "sha1": sha1_hex(java_body),
                        "size": java_body.len(),
                        "url": "__URL__/java-bin"
                    }
                }
            }
        }
    });
    let java_sha = sha1_hex(java_body);
    let url = serve_in_background(move |url| {
        let manifest = manifest_body.to_string().replace("__URL__", url);
        vec![
            ("/manifest.json".to_owned(), manifest),
            ("/java-bin".to_owned(), java_body.to_owned()),
        ]
    });
    let manifest_text = json!({
        "files": {
            exe_rel: {
                "type": "file",
                "executable": true,
                "downloads": {
                    "raw": {
                        "sha1": java_sha,
                        "size": java_body.len(),
                        "url": format!("{url}/java-bin")
                    }
                }
            }
        }
    })
    .to_string();
    let index = json!({
        platform: {
            "java-runtime-delta": [{
                "manifest": {
                    "sha1": sha1_hex(&manifest_text),
                    "size": manifest_text.len(),
                    "url": format!("{url}/manifest.json")
                },
                "version": {
                    "name": "21.0.13",
                    "released": "2026-11-30T00:00:00+00:00"
                }
            }],
            "jre-legacy": [{
                "manifest": {
                    "sha1": sha1_hex(&manifest_text),
                    "size": manifest_text.len(),
                    "url": format!("{url}/manifest.json")
                },
                "version": {
                    "name": "8u202",
                    "released": "2019-01-01T00:00:00+00:00"
                }
            }]
        }
    });
    let cache = data_home.join("kiri/cache");
    fs::create_dir_all(&cache).unwrap();
    fs::write(cache.join("java_runtime_index.json"), index.to_string()).unwrap();
    Some(platform)
}

#[cfg(unix)]
#[test]
fn available_install_repair_list_remove_and_prune_work_end_to_end() {
    let data_home = data_home_with_installable_version("cli-java-e2e");
    const JAVA_SCRIPT: &str = "#!/bin/sh\necho 'openjdk version \"21.0.13\"' >&2\necho 'OpenJDK Runtime Environment Microsoft-1' >&2\n";
    if seed_runtime_index(&data_home, JAVA_SCRIPT).is_none() {
        return;
    }

    let avail = kiri_in(&data_home, &["java", "available"]);
    assert!(avail.status.success(), "{}", stderr(&avail));
    assert!(
        stdout(&avail).contains("java-runtime-delta"),
        "{}",
        stdout(&avail)
    );
    assert!(stdout(&avail).contains("available"), "{}", stdout(&avail));

    // Unknown target suggests available runtimes
    let bad = kiri_in(&data_home, &["java", "install", "java-runtime-delt"]);
    assert!(!bad.status.success());
    assert!(
        stderr(&bad).contains("similar runtimes: java-runtime-delta"),
        "{}",
        stderr(&bad)
    );

    // Install by major version
    let installed = kiri_in(&data_home, &["java", "install", "21"]);
    assert!(installed.status.success(), "{}", stderr(&installed));
    let install_out = stdout(&installed);
    assert!(
        install_out.contains("installed java-runtime-delta"),
        "{install_out}"
    );
    assert!(install_out.contains("21.0.13"), "{install_out}");

    // List shows managed runtime
    let list_out = kiri_in(&data_home, &["java", "list"]);
    assert!(list_out.status.success(), "{}", stderr(&list_out));
    assert!(
        stdout(&list_out).contains("Managed runtimes:"),
        "{}",
        stdout(&list_out)
    );
    assert!(
        stdout(&list_out).contains("java-runtime-delta"),
        "{}",
        stdout(&list_out)
    );

    // Install a second runtime and repair a corrupted file
    let install_legacy = kiri_in(&data_home, &["java", "install", "jre-legacy"]);
    assert!(
        install_legacy.status.success(),
        "{}",
        stderr(&install_legacy)
    );
    let legacy_java = data_home.join("kiri/runtimes/jre-legacy/bin/java");
    if legacy_java.is_file() {
        fs::write(&legacy_java, "corrupted").unwrap();
        let repair = kiri_in(&data_home, &["java", "install", "jre-legacy"]);
        assert!(repair.status.success(), "{}", stderr(&repair));
        assert_eq!(fs::read_to_string(&legacy_java).unwrap(), JAVA_SCRIPT);
    }

    // Create an instance using java-runtime-delta
    let add_inst = kiri_in(&data_home, &["instance", "add", "main", "1.0"]);
    assert!(add_inst.status.success(), "{}", stderr(&add_inst));
    let ver_json = data_home.join("kiri/versions/1.0/1.0.json");
    fs::create_dir_all(ver_json.parent().unwrap()).unwrap();
    fs::write(
        &ver_json,
        json!({
            "id": "1.0",
            "javaVersion": { "component": "java-runtime-delta", "majorVersion": 21 }
        })
        .to_string(),
    )
    .unwrap();

    // Check single and all instances
    let check_all = kiri_in(&data_home, &["java", "check"]);
    assert!(check_all.status.success(), "{}", stderr(&check_all));
    assert!(
        stdout(&check_all).contains("java-runtime-delta"),
        "{}",
        stdout(&check_all)
    );
    assert!(stdout(&check_all).contains("ok"), "{}", stdout(&check_all));

    let check_one = kiri_in(&data_home, &["java", "check", "main"]);
    assert!(check_one.status.success(), "{}", stderr(&check_one));
    let detail = stdout(&check_one);
    assert!(detail.contains("managed (java-runtime-delta)"), "{detail}");
    assert!(detail.contains("21.0.13 (Microsoft)"), "{detail}");

    // Prune removes jre-legacy and keeps java-runtime-delta
    let prune_no_tty = kiri_in(&data_home, &["java", "prune"]);
    assert!(!prune_no_tty.status.success());
    assert!(
        stderr(&prune_no_tty).contains("--yes"),
        "{}",
        stderr(&prune_no_tty)
    );

    let pruned = kiri_in(&data_home, &["java", "prune", "--yes"]);
    assert!(pruned.status.success(), "{}", stderr(&pruned));
    assert!(
        stdout(&pruned).contains("jre-legacy"),
        "{}",
        stdout(&pruned)
    );
    assert!(!data_home.join("kiri/runtimes/jre-legacy").exists());
    assert!(data_home.join("kiri/runtimes/java-runtime-delta").is_dir());

    // Remove missing runtime gives helpful suggestion (NOT offline download hint)
    let missing = kiri_in(
        &data_home,
        &["java", "remove", "java-runtime-delt", "--yes"],
    );
    assert!(!missing.status.success());
    let missing_err = stderr(&missing);
    assert!(
        missing_err.contains("Java runtime not found"),
        "{missing_err}"
    );
    assert!(
        missing_err.contains("similar runtimes: java-runtime-delta"),
        "{missing_err}"
    );
    assert!(!missing_err.contains("--offline"), "{missing_err}");

    // Remove requires --yes without tty, then succeeds with --yes
    let no_yes = kiri_in(&data_home, &["java", "remove", "java-runtime-delta"]);
    assert!(!no_yes.status.success());
    assert!(stderr(&no_yes).contains("--yes"), "{}", stderr(&no_yes));
    assert!(
        stderr(&no_yes).contains("used by main"),
        "{}",
        stderr(&no_yes)
    );

    let removed = kiri_in(
        &data_home,
        &["java", "remove", "java-runtime-delta", "--yes"],
    );
    assert!(removed.status.success(), "{}", stderr(&removed));
    assert!(!data_home.join("kiri/runtimes/java-runtime-delta").exists());

    // Check detects not installed managed runtime now
    let check_after = kiri_in(&data_home, &["java", "check", "main", "--json"]);
    assert!(check_after.status.success(), "{}", stderr(&check_after));
    let parsed: Value = serde_json::from_str(&stdout(&check_after)).unwrap();
    assert_eq!(parsed["status"], "not installed");
    assert_eq!(parsed["source"]["kind"], "notInstalled");
}

#[cfg(unix)]
#[test]
fn list_includes_java_home_binary_in_system_javas() {
    let data_home = data_home_with_manifest("cli-java-system");
    let fake_home = data_home.join("custom-home");
    let fake_java = fake_home.join("bin/java");
    write_fake_java(
        &fake_java,
        "17.0.11",
        "OpenJDK Runtime Environment Temurin-17",
    );

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_kiri"))
        .args(["java", "list", "--json"])
        .env("KIRI_DATA_DIR", data_home.join("kiri"))
        .env("JAVA_HOME", &fake_home)
        .env("HTTPS_PROXY", "http://127.0.0.1:1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let value: Value = serde_json::from_str(&stdout(&output)).unwrap();
    let expected = fake_java.to_string_lossy().into_owned();
    assert!(
        value["system"].as_array().unwrap().iter().any(|entry| {
            entry["executable"] == expected
                && entry["majorVersion"] == 17
                && entry["vendor"] == "Eclipse Temurin"
                && entry["source"] == "javaHome"
        }),
        "{value}"
    );
}
