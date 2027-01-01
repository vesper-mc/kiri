use kiri_meta::{
    runtime::{RuntimeEntry, RuntimeIndex, RuntimeManifest, RuntimeVersion, parse_version_major},
    version::Download,
};

fn download(sha1: &str, size: u64, url: &str) -> Download {
    Download {
        sha1: sha1.into(),
        size,
        url: url.into(),
    }
}

#[test]
fn index_maps_platform_and_component_to_releases() {
    let index: RuntimeIndex = serde_json::from_str(
        r#"{
            "linux": {
                "java-runtime-delta": [{
                    "availability": {"group": 1158, "progress": 100},
                    "manifest": {"sha1": "475a", "size": 83629, "url": "https://example.invalid/manifest.json"},
                    "version": {"name": "21.0.13.1-1", "released": "2026-11-30T12:06:29+00:00"}
                }],
                "minecraft-java-exe": []
            },
            "gamecore": {}
        }"#,
    )
    .unwrap();

    let releases = &index.platforms["linux"]["java-runtime-delta"];
    assert_eq!(releases.len(), 1);
    assert_eq!(
        releases[0].manifest,
        download("475a", 83629, "https://example.invalid/manifest.json")
    );
    assert_eq!(
        releases[0].version,
        Some(RuntimeVersion {
            name: "21.0.13.1-1".into(),
            released: Some("2026-11-30T12:06:29+00:00".into()),
        })
    );
    assert_eq!(
        releases[0]
            .version
            .as_ref()
            .and_then(RuntimeVersion::major_version),
        Some(21)
    );
    assert!(index.platforms["linux"]["minecraft-java-exe"].is_empty());
    assert!(index.platforms["gamecore"].is_empty());
}

#[test]
fn release_without_version_deserializes() {
    let index: RuntimeIndex = serde_json::from_str(
        r#"{"linux": {"java-runtime-delta": [{"manifest": {"sha1": "aa", "size": 1, "url": "u"}}]}}"#,
    )
    .unwrap();

    assert_eq!(
        index.platforms["linux"]["java-runtime-delta"][0].version,
        None
    );
}

#[test]
fn parses_major_version_across_legacy_and_modern_formats() {
    assert_eq!(parse_version_major("1.8.0_292"), Some(8));
    assert_eq!(parse_version_major("8u51"), Some(8));
    assert_eq!(parse_version_major("17.0.15"), Some(17));
    assert_eq!(parse_version_major("21.0.13.1-1"), Some(21));
    assert_eq!(parse_version_major("25.0.4.1"), Some(25));
    assert_eq!(parse_version_major("22-ea"), Some(22));
    assert_eq!(parse_version_major("21+35"), Some(21));

    assert_eq!(parse_version_major(""), None);
    assert_eq!(parse_version_major("abc"), None);
    assert_eq!(parse_version_major("0.1"), None);
    assert_eq!(parse_version_major("1"), None);
}

#[test]
fn manifest_reads_files_directories_and_links() {
    let manifest: RuntimeManifest = serde_json::from_str(
        r#"{"files": {
            "bin": {"type": "directory"},
            "bin/java": {
                "type": "file",
                "executable": true,
                "downloads": {
                    "lzma": {"sha1": "aa", "size": 2, "url": "https://example.invalid/lzma"},
                    "raw": {"sha1": "bb", "size": 12, "url": "https://example.invalid/raw"}
                }
            },
            "lib/modules": {
                "type": "file",
                "executable": false,
                "downloads": {"raw": {"sha1": "cc", "size": 5, "url": "https://example.invalid/modules"}}
            },
            "legal/license": {"type": "link", "target": "../java.base/license"}
        }}"#,
    )
    .unwrap();

    assert_eq!(manifest.files["bin"], RuntimeEntry::Directory);
    assert!(matches!(
        &manifest.files["bin/java"],
        RuntimeEntry::File { downloads, executable: true }
            if downloads.raw == download("bb", 12, "https://example.invalid/raw")
    ));
    assert!(matches!(
        &manifest.files["lib/modules"],
        RuntimeEntry::File {
            executable: false,
            ..
        }
    ));
    assert_eq!(
        manifest.files["legal/license"],
        RuntimeEntry::Link {
            target: "../java.base/license".into()
        }
    );
}

#[test]
fn file_without_executable_flag_is_not_executable() {
    let manifest: RuntimeManifest = serde_json::from_str(
        r#"{"files": {"a": {
            "type": "file",
            "downloads": {"raw": {"sha1": "bb", "size": 1, "url": "u"}}
        }}}"#,
    )
    .unwrap();

    assert!(matches!(
        manifest.files["a"],
        RuntimeEntry::File {
            executable: false,
            ..
        }
    ));
}

#[test]
fn files_are_ordered_so_parents_come_before_children() {
    let manifest: RuntimeManifest = serde_json::from_str(
        r#"{"files": {"bin/java": {"type": "directory"}, "bin": {"type": "directory"}}}"#,
    )
    .unwrap();

    let paths: Vec<_> = manifest.files.keys().map(String::as_str).collect();
    assert_eq!(paths, ["bin", "bin/java"]);
}

#[test]
fn unknown_entry_type_is_rejected() {
    let parsed = serde_json::from_str::<RuntimeManifest>(r#"{"files": {"a": {"type": "socket"}}}"#);

    assert!(parsed.is_err());
}
