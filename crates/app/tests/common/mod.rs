#![allow(dead_code)]

use std::{fs, path::PathBuf};

use kiri_core::paths::Paths;
use sha1::{Digest, Sha1};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

pub fn fresh_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn sha1_hex(contents: &str) -> String {
    hex::encode(Sha1::digest(contents))
}

/// Answers with 404 for paths without a route. Query strings are ignored.
pub async fn serve(build: impl FnOnce(&str) -> Vec<(String, String)>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let routes = build(&url);
    tokio::spawn(async move {
        loop {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut received = Vec::new();
            let mut buffer = [0; 4096];
            while !received.windows(4).any(|end| end == b"\r\n\r\n") {
                match socket.read(&mut buffer).await.unwrap() {
                    0 => break,
                    read => received.extend_from_slice(&buffer[..read]),
                }
            }

            let request = String::from_utf8_lossy(&received);
            let target = request.split_whitespace().nth(1).unwrap_or_default();
            let path = target.split('?').next().unwrap_or_default();
            let (status, body) = routes
                .iter()
                .find(|(route, _)| route == path)
                .map_or((404, ""), |(_, body)| (200, body.as_str()));
            let response = format!(
                "HTTP/1.1 {status} Test\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = socket.write_all(response.as_bytes()).await;
        }
    });
    url
}

/// Minecraft 1.0 and 2.0 can be installed from a local server.
pub async fn paths_with_installable_versions(name: &str) -> Paths {
    const INDEX: &str = r#"{"objects": {}}"#;
    let version_json = |url: &str, id: &str| {
        format!(
            r#"{{"id": "{id}", "type": "release", "mainClass": "Main", "assets": "1",
                "minecraftArguments": "--username ${{auth_player_name}}",
                "assetIndex": {{"id": "1", "totalSize": 1, "sha1": "{}", "size": {}, "url": "{url}/index.json"}},
                "downloads": {{"client": {{"sha1": "{}", "size": 6, "url": "{url}/client.jar"}}}},
                "libraries": []}}"#,
            sha1_hex(INDEX),
            INDEX.len(),
            sha1_hex("client"),
        )
    };
    let url = serve(|url| {
        vec![
            ("/1.0.json".to_owned(), version_json(url, "1.0")),
            ("/2.0.json".to_owned(), version_json(url, "2.0")),
            ("/index.json".to_owned(), INDEX.to_owned()),
            ("/client.jar".to_owned(), "client".to_owned()),
        ]
    })
    .await;
    let entry = |id: &str| {
        format!(
            r#"{{"id": "{id}", "type": "release", "url": "{url}/{id}.json", "sha1": "{}",
                "releaseTime": "2024-01-01T00:00:00+00:00"}}"#,
            sha1_hex(&version_json(&url, id))
        )
    };
    let paths = Paths::new(fresh_dir(name));
    fs::create_dir_all(paths.cache()).unwrap();
    fs::write(
        paths.cache().join("version_manifest_v2.json"),
        format!(
            r#"{{"latest": {{"release": "2.0", "snapshot": "2.0"}}, "versions": [{}, {}]}}"#,
            entry("2.0"),
            entry("1.0")
        ),
    )
    .unwrap();
    paths
}
