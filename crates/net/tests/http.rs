mod common;

use common::Server;
use kiri_net::http;

#[tokio::test]
async fn client_identifies_itself_as_kiri() {
    let server = Server::start(200, "ok").await;
    let body = http::client()
        .unwrap()
        .get(&server.url)
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();

    assert_eq!(body, "ok");
    let request = server.requests().remove(0).to_ascii_lowercase();
    assert!(request.contains(&format!(
        "user-agent: kiri/{} ({})",
        env!("CARGO_PKG_VERSION"),
        env!("CARGO_PKG_REPOSITORY").to_ascii_lowercase()
    )));
}
