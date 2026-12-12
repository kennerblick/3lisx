#![allow(clippy::unwrap_used)]

mod common;

use common::{Backend, Proxy, get, plain_config, status};
use elisx_proxy::Limits;
use tokio::{io::AsyncWriteExt, net::TcpStream};

async fn start(limits: Limits) -> (Proxy, Backend) {
    let backend = Backend::start().await;
    let config = plain_config(backend.address) + "[health]\naddress = \"127.0.0.1:0\"";
    (Proxy::start(&config, limits), backend)
}

async fn health(proxy: &Proxy, path: &str) -> String {
    let mut stream = TcpStream::connect(proxy.addresses[1]).await.unwrap();
    stream.write_all(get(path).as_bytes()).await.unwrap();
    common::read_all(&mut stream).await
}

#[tokio::test]
async fn health_is_separate_from_sites() {
    let (proxy, backend) = start(Limits::default()).await;
    let response = health(&proxy, "/health").await;
    assert_eq!(status(&response), "200");
    assert!(response.ends_with("\r\n\r\nok\n"), "{response}");
    assert_eq!(status(&health(&proxy, "/").await), "404");
    assert_eq!(backend.requests(), 0);

    // On the public address it is a path like any other.
    assert!(proxy.get("/health").await.contains("GET /health"));
    assert_eq!(backend.requests(), 1);
}

#[tokio::test]
async fn health_answers_when_all_connections_are_taken() {
    let (proxy, _backend) = start(Limits {
        connections: 1,
        ..Limits::default()
    })
    .await;
    let _idle = proxy.connect().await;
    assert_eq!(status(&health(&proxy, "/health").await), "200");
}

#[tokio::test]
async fn silent_health_clients_are_disconnected() {
    let (proxy, _backend) = start(Limits::default()).await;
    let mut silent = TcpStream::connect(proxy.addresses[1]).await.unwrap();
    assert_eq!(common::read_all(&mut silent).await, "");
}
