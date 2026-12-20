mod common;

use kiri_meta::loader::LoaderKind;
use kiri_mods::{Error, client::ModrinthClient};

#[tokio::test]
async fn search_sends_query_facets_and_limit() {
    let server = common::Server::serve(|_| {
        let body = r#"{
            "hits": [{
                "project_id": "AANobbMI",
                "slug": "sodium",
                "title": "Sodium",
                "description": "Fast renderer",
                "downloads": 1234,
                "categories": ["fabric"],
                "versions": ["1.20.1"]
            }],
            "total_hits": 1
        }"#;
        (200, body.as_bytes().to_vec())
    })
    .await;

    let http = kiri_net::http::client().unwrap();
    let client = ModrinthClient::new(&http).with_base_url(&server.url);
    let response = client
        .search("sodium", Some("1.20.1"), Some(LoaderKind::Quilt), 10)
        .await
        .unwrap();

    assert_eq!(response.hits.len(), 1);
    assert_eq!(response.hits[0].slug, "sodium");
    let request = server.requests().pop().unwrap();
    assert!(request.starts_with("GET /search?"));
    assert!(request.contains("query=sodium"));
    assert!(request.contains("limit=10"));
    assert!(request.contains("project_type%3Amod"));
    assert!(request.contains("versions%3A1.20.1"));
    assert!(request.contains("categories%3Aquilt"));
    assert!(request.contains("categories%3Afabric"));
}

#[tokio::test]
async fn project_maps_404_to_not_found() {
    let server = common::Server::serve(|_| (404, b"not found".to_vec())).await;
    let http = kiri_net::http::client().unwrap();
    let client = ModrinthClient::new(&http).with_base_url(&server.url);

    let error = client.project("missing-mod").await.unwrap_err();
    assert!(matches!(
        error,
        Error::NotFound {
            what: "mod",
            name
        } if name == "missing-mod"
    ));
}

#[tokio::test]
async fn project_versions_passes_loader_and_game_version_filters() {
    let server = common::Server::serve(|_| {
        let body = r#"[{
            "id": "v1",
            "project_id": "p1",
            "name": "Mod 1.0",
            "version_number": "1.0.0",
            "game_versions": ["1.20.1"],
            "loaders": ["fabric"],
            "version_type": "release",
            "date_published": "2024-01-01T00:00:00Z",
            "files": [],
            "dependencies": []
        }]"#;
        (200, body.as_bytes().to_vec())
    })
    .await;

    let http = kiri_net::http::client().unwrap();
    let client = ModrinthClient::new(&http).with_base_url(&server.url);
    let versions = client
        .project_versions("sodium", "1.20.1", LoaderKind::Fabric)
        .await
        .unwrap();

    assert_eq!(versions.len(), 1);
    let request = server.requests().pop().unwrap();
    assert!(request.starts_with("GET /project/sodium/version?"));
    assert!(request.contains("loaders="));
    assert!(request.contains("game_versions="));
}

#[tokio::test]
async fn version_maps_404_to_not_found() {
    let server = common::Server::serve(|_| (404, b"not found".to_vec())).await;
    let http = kiri_net::http::client().unwrap();
    let client = ModrinthClient::new(&http).with_base_url(&server.url);

    let error = client.version("missing-version").await.unwrap_err();
    assert!(matches!(
        error,
        Error::NotFound {
            what: "mod version",
            name
        } if name == "missing-version"
    ));
}

#[tokio::test]
async fn search_modpacks_filters_by_modpack_project_type() {
    let server = common::Server::serve(|_| {
        let body = r#"{
            "hits": [{
                "project_id": "1KVo5zza",
                "slug": "fabulously-optimized",
                "title": "Fabulously Optimized",
                "description": "Fast pack",
                "downloads": 999,
                "categories": ["fabric"],
                "versions": ["1.20.1"]
            }],
            "total_hits": 1
        }"#;
        (200, body.as_bytes().to_vec())
    })
    .await;

    let http = kiri_net::http::client().unwrap();
    let client = ModrinthClient::new(&http).with_base_url(&server.url);
    let response = client.search_modpacks("fabulously", 5).await.unwrap();

    assert_eq!(response.hits.len(), 1);
    assert_eq!(response.hits[0].slug, "fabulously-optimized");
    let request = server.requests().pop().unwrap();
    assert!(request.starts_with("GET /search?"));
    assert!(request.contains("query=fabulously"));
    assert!(request.contains("limit=5"));
    assert!(request.contains("project_type%3Amodpack"));
}

#[tokio::test]
async fn all_project_versions_omits_filters_and_maps_404() {
    let server = common::Server::serve(|path| {
        if path == "/project/missing/version" {
            return (404, b"not found".to_vec());
        }

        let body = r#"[{
            "id": "pv1",
            "project_id": "p1",
            "name": "Pack 1.0",
            "version_number": "1.0.0",
            "game_versions": ["1.20.1"],
            "loaders": ["fabric"],
            "version_type": "release",
            "date_published": "2024-01-01T00:00:00Z",
            "files": [],
            "dependencies": []
        }]"#;
        (200, body.as_bytes().to_vec())
    })
    .await;

    let http = kiri_net::http::client().unwrap();
    let client = ModrinthClient::new(&http).with_base_url(&server.url);
    let versions = client.all_project_versions("my-pack").await.unwrap();
    assert_eq!(versions.len(), 1);
    assert_eq!(versions[0].id, "pv1");
    let request = server.requests().remove(0);
    assert!(request.starts_with("GET /project/my-pack/version "));

    let error = client.all_project_versions("missing").await.unwrap_err();
    assert!(matches!(
        error,
        Error::NotFound {
            what: "modpack",
            name
        } if name == "missing"
    ));
}
