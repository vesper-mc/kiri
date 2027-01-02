#![allow(dead_code)]

use std::{
    fs,
    io::{Cursor, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
};

use kiri_net::event::Event;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    sync::mpsc::UnboundedReceiver,
};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

pub fn fresh_dir(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn drain(receiver: &mut UnboundedReceiver<Event>) -> Vec<Event> {
    std::iter::from_fn(|| receiver.try_recv().ok()).collect()
}

pub fn zip_bytes(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
    for (name, contents) in entries {
        writer.start_file(*name, options).unwrap();
        writer.write_all(contents.as_bytes()).unwrap();
    }

    writer.finish().unwrap().into_inner()
}

pub struct Server {
    pub url: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub async fn start(status: u16, body: &'static str) -> Self {
        Self::sequence(&[(status, body)]).await
    }

    pub async fn sequence(responses: &[(u16, &'static str)]) -> Self {
        let last = *responses.last().unwrap();
        let mut queue = Vec::from(responses).into_iter();
        Self::serve(move |_| {
            let (status, body) = queue.next().unwrap_or(last);
            (status, body.as_bytes().to_vec())
        })
        .await
    }

    pub async fn routes(build: impl FnOnce(&str) -> Vec<(String, Vec<u8>)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let routes = build(&url);
        Self::serve_on(listener, url, move |path| {
            routes
                .iter()
                .find(|(route, _)| route == path)
                .map_or((404, Vec::new()), |(_, body)| (200, body.clone()))
        })
    }

    pub async fn serve(handler: impl FnMut(&str) -> (u16, Vec<u8>) + Send + 'static) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        Self::serve_on(listener, url, handler)
    }

    fn serve_on(
        listener: TcpListener,
        url: String,
        mut handler: impl FnMut(&str) -> (u16, Vec<u8>) + Send + 'static,
    ) -> Self {
        let requests = Arc::new(Mutex::new(Vec::new()));

        tokio::spawn({
            let requests = Arc::clone(&requests);
            async move {
                loop {
                    let (mut socket, _) = listener.accept().await.unwrap();
                    let request = read_request(&mut socket).await;
                    let path = request.split_whitespace().nth(1).unwrap_or_default();
                    let (status, body) = handler(path);
                    requests.lock().unwrap().push(request);

                    let head = format!(
                        "HTTP/1.1 {status} Test\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                        body.len()
                    );
                    socket.write_all(head.as_bytes()).await.unwrap();
                    socket.write_all(&body).await.unwrap();
                }
            }
        });

        Self { url, requests }
    }

    pub fn requests(&self) -> Vec<String> {
        self.requests.lock().unwrap().clone()
    }

    pub fn requested_paths(&self) -> Vec<String> {
        self.requests()
            .iter()
            .map(|request| {
                request
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or_default()
                    .to_owned()
            })
            .collect()
    }
}

async fn read_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut received = Vec::new();
    let mut buffer = [0; 4096];
    loop {
        let read = socket.read(&mut buffer).await.unwrap();
        received.extend_from_slice(&buffer[..read]);
        let text = String::from_utf8_lossy(&received);
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            if read == 0 {
                return text.into_owned();
            }

            continue;
        };
        let expected = head
            .lines()
            .filter_map(|line| {
                line.to_ascii_lowercase()
                    .strip_prefix("content-length:")
                    .map(str::to_owned)
            })
            .find_map(|length| length.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if body.len() >= expected || read == 0 {
            return text.into_owned();
        }
    }
}

pub fn stored(paths: &kiri_core::paths::Paths, name: &str) -> kiri_core::instance::Instance {
    use kiri_registry::PersistedRegistry;

    kiri_core::registry::instance::InstanceRegistry::load(paths)
        .unwrap()
        .entries()
        .get(name)
        .unwrap()
        .clone()
}

pub fn id(name: &str) -> kiri_core::instance::InstanceId {
    kiri_core::instance::InstanceId::parse(name).unwrap()
}
