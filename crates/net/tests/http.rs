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

#[tokio::test(start_paused = true)]
async fn a_server_that_never_answers_times_out() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());

    let request = http::client().unwrap().get(url).send();
    let answer = tokio::time::timeout(std::time::Duration::from_secs(600), request).await;

    let error = answer.expect("the client gives up by itself").unwrap_err();
    assert!(error.is_timeout(), "{error:?}");
}
