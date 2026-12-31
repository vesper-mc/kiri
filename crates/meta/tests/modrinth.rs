use kiri_meta::{
    loader::LoaderKind,
    modrinth::{
        DependencyType, Project, ProjectVersion, SearchResponse, VersionType, loader_filters,
        select_version,
    },
};

fn version_json(id: &str, version_number: &str, version_type: &str) -> ProjectVersion {
    serde_json::from_str(&format!(
        r#"{{
            "id": "{id}",
            "project_id": "AANobbMI",
            "name": "Sodium {version_number}",
            "version_number": "{version_number}",
            "game_versions": ["1.20.1"],
            "loaders": ["fabric"],
            "version_type": "{version_type}",
            "date_published": "2024-01-01T00:00:00Z",
            "files": [],
            "dependencies": []
        }}"#
    ))
    .unwrap()
}

#[test]
fn deserializes_search_response() {
    let payload = r#"{
        "hits": [{
            "project_id": "AANobbMI",
            "slug": "sodium",
            "title": "Sodium",
            "description": "Rendering engine optimization mod",
            "downloads": 42000000,
            "categories": ["optimization"],
            "versions": ["1.20.1", "1.21"]
        }],
        "total_hits": 1
    }"#;
    let response: SearchResponse = serde_json::from_str(payload).unwrap();
    assert_eq!(response.total_hits, 1);
    assert_eq!(response.hits.len(), 1);
    assert_eq!(response.hits[0].slug, "sodium");
    assert_eq!(response.hits[0].project_id, "AANobbMI");
    assert_eq!(response.hits[0].downloads, 42_000_000);
}

#[test]
fn deserializes_project() {
    let payload = r#"{
        "id": "AANobbMI",
        "slug": "sodium",
        "title": "Sodium",
        "description": "Modern rendering engine",
        "project_type": "mod"
    }"#;
    let project: Project = serde_json::from_str(payload).unwrap();
    assert_eq!(project.id, "AANobbMI");
    assert_eq!(project.project_type, "mod");
}

#[test]
fn deserializes_version_and_picks_primary_file() {
    let payload = r#"{
        "id": "v1",
        "project_id": "AANobbMI",
        "name": "Sodium 0.5.8",
        "version_number": "mc1.20.1-0.5.8",
        "game_versions": ["1.20.1"],
        "loaders": ["fabric"],
        "version_type": "release",
        "date_published": "2024-02-01T00:00:00Z",
        "files": [
            {
                "hashes": { "sha1": "0000000000000000000000000000000000000001" },
                "url": "https://cdn.example/sources.jar",
                "filename": "sodium-sources.jar",
                "primary": false,
                "size": 100
            },
            {
                "hashes": {
                    "sha1": "0000000000000000000000000000000000000002",
                    "sha512": "abcd"
                },
                "url": "https://cdn.example/sodium.jar",
                "filename": "sodium.jar",
                "primary": true,
                "size": 200
            }
        ],
        "dependencies": [
            {
                "version_id": null,
                "project_id": "P7dR8mSH",
                "dependency_type": "required"
            }
        ]
    }"#;
    let version: ProjectVersion = serde_json::from_str(payload).unwrap();
    assert_eq!(version.version_type, VersionType::Release);
    assert_eq!(version.primary_file().unwrap().filename, "sodium.jar");
    assert_eq!(
        version.dependencies[0].dependency_type,
        DependencyType::Required
    );
    assert_eq!(
        version.dependencies[0].project_id.as_deref(),
        Some("P7dR8mSH")
    );
}

#[test]
fn primary_file_falls_back_to_first_file() {
    let payload = r#"{
        "id": "v1",
        "project_id": "p1",
        "name": "One",
        "version_number": "1.0.0",
        "date_published": "2024-01-01T00:00:00Z",
        "files": [
            {
                "hashes": { "sha1": "1111111111111111111111111111111111111111" },
                "url": "https://cdn.example/first.jar",
                "filename": "first.jar",
                "size": 10
            }
        ]
    }"#;
    let version: ProjectVersion = serde_json::from_str(payload).unwrap();
    assert_eq!(version.primary_file().unwrap().filename, "first.jar");
}

#[test]
fn loader_filters_match_modrinth_expectations() {
    assert_eq!(loader_filters(LoaderKind::Fabric), &["fabric"]);
    assert_eq!(loader_filters(LoaderKind::Forge), &["forge"]);
    assert_eq!(loader_filters(LoaderKind::NeoForge), &["neoforge"]);
    assert_eq!(loader_filters(LoaderKind::Quilt), &["quilt", "fabric"]);
    assert_eq!(
        loader_filters(LoaderKind::Paper),
        &["paper", "spigot", "bukkit"]
    );
}

#[test]
fn select_version_prefers_release_then_beta_then_alpha() {
    let all = vec![
        version_json("a1", "1.0-alpha", "alpha"),
        version_json("b1", "1.0-beta", "beta"),
        version_json("r1", "1.0.0", "release"),
    ];
    assert_eq!(select_version(&all, None).unwrap().id, "r1");

    let beta_only = vec![
        version_json("a1", "1.0-alpha", "alpha"),
        version_json("b1", "1.0-beta", "beta"),
    ];
    assert_eq!(select_version(&beta_only, None).unwrap().id, "b1");

    let alpha_only = vec![version_json("a1", "1.0-alpha", "alpha")];
    assert_eq!(select_version(&alpha_only, None).unwrap().id, "a1");
    assert!(select_version(&[], None).is_none());
}

#[test]
fn select_version_matches_pinned_id_or_version_number() {
    let versions = vec![
        version_json("id-1", "1.0.0", "release"),
        version_json("id-2", "1.1.0-beta", "beta"),
    ];
    assert_eq!(select_version(&versions, Some("id-2")).unwrap().id, "id-2");
    assert_eq!(
        select_version(&versions, Some("1.1.0-beta")).unwrap().id,
        "id-2"
    );
    assert!(select_version(&versions, Some("missing")).is_none());
}
