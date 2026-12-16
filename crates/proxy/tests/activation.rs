//! Replacing the configuration of a running server.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU16, Ordering},
    },
    time::Duration,
};

use common::{Backend, Proxy, get, plain_config, read_all, status};
use elisx_proxy::Limits;
use http_body_util::{BodyExt, Empty};
use hyper::{Request, body::Bytes, client::conn::http1};
use hyper_util::rt::TokioIo;
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    time::sleep,
};

const EXTRA_LISTENER: &str =
    "[[listener]]\nname = \"extra\"\nprotocol = \"http\"\naddress = \"127.0.0.1:";

fn with_listener(config: &str, port: u16) -> String {
    format!("{config}{EXTRA_LISTENER}{port}\"\n").replace(
        "listeners = [\"http\"]",
        "listeners = [\"http\", \"extra\"]",
    )
}

/// Below the range that the system gives to outgoing connections, which could take a port
/// between this check and its use.
async fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(20_000);
    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        if TcpListener::bind(("127.0.0.1", port)).await.is_ok() {
            return port;
        }
    }
}

/// Sends requests over one connection until `done`, and returns their number.
async fn keep_asking(stream: TcpStream, done: Arc<AtomicBool>) -> usize {
    let (mut client, connection) = http1::handshake(TokioIo::new(stream)).await.unwrap();
    tokio::spawn(connection);
    let mut count = 0;
    while !done.load(Ordering::Relaxed) {
        let request = Request::builder()
            .header("host", "example.com")
            .body(Empty::<Bytes>::new())
            .unwrap();
        client.ready().await.unwrap();
        let response = client.send_request(request).await.unwrap();
        assert_eq!(response.status(), 200);
        response.into_body().collect().await.unwrap();
        count += 1;
    }
    count
}

#[tokio::test(flavor = "multi_thread")]
async fn no_request_is_lost_under_load() {
    let (a, b) = (Backend::start().await, Backend::start().await);
    let mut proxy = Proxy::plain(a.address, Limits::default());
    let done = Arc::new(AtomicBool::new(false));
    let mut clients = Vec::new();
    for _ in 0..8 {
        clients.push(tokio::spawn(keep_asking(
            proxy.connect().await,
            done.clone(),
        )));
    }

    for backend in [&b, &a].into_iter().cycle().take(20) {
        proxy.activate(&plain_config(backend.address)).unwrap();
        assert_eq!(status(&proxy.get("/").await), "200");
        sleep(Duration::from_millis(20)).await;
    }
    done.store(true, Ordering::Relaxed);

    let mut sent = 20;
    for client in clients {
        sent += client.await.unwrap();
    }
    assert_eq!(a.requests() + b.requests(), sent);
    assert!(a.requests() > 10 && b.requests() > 10);
}

#[tokio::test]
async fn running_requests_keep_the_old_configuration() {
    let (a, b) = (Backend::start().await, Backend::start().await);
    let mut proxy = Proxy::plain(a.address, Limits::default());
    let mut running = proxy.connect().await;
    running.write_all(get("/slow").as_bytes()).await.unwrap();
    sleep(Duration::from_millis(100)).await;

    proxy.activate(&plain_config(b.address)).unwrap();
    proxy.get("/").await;

    assert_eq!(status(&read_all(&mut running).await), "200");
    assert_eq!((a.requests(), b.requests()), (1, 1));
}

#[tokio::test]
async fn failed_activation_changes_nothing() {
    let (a, b) = (Backend::start().await, Backend::start().await);
    let mut proxy = Proxy::plain(a.address, Limits::default());
    let before = proxy.addresses.clone();
    let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let occupied = occupied.local_addr().unwrap();
    let free = free_port().await;
    let new = plain_config(b.address);

    let one_address_taken = with_listener(&new, free)
        + &format!("{EXTRA_LISTENER}{}\"\n", occupied.port()).replace("extra", "taken");
    let health_address_taken =
        with_listener(&new, free) + &format!("[health]\naddress = \"{occupied}\"\n");
    let incomplete = new.replace("upstream = \"app\"", "upstream = \"missing\"");

    for config in [one_address_taken, health_address_taken, incomplete] {
        proxy.activate(&config).unwrap_err();
        assert_eq!(proxy.addresses, before);
        assert_eq!(status(&proxy.get("/").await), "200");
        assert!(TcpStream::connect(("127.0.0.1", free)).await.is_err());
    }
    assert_eq!((a.requests(), b.requests()), (3, 0));
}

#[tokio::test]
async fn addresses_are_opened_and_closed() {
    let backend = Backend::start().await;
    let mut proxy = Proxy::plain(backend.address, Limits::default());
    let (extra, health) = (free_port().await, free_port().await);
    let plain = plain_config(backend.address);
    let more =
        with_listener(&plain, extra) + &format!("[health]\naddress = \"127.0.0.1:{health}\"");

    proxy.activate(&more).unwrap();
    let mut running = TcpStream::connect(("127.0.0.1", extra)).await.unwrap();
    running.write_all(get("/slow").as_bytes()).await.unwrap();
    let mut check = TcpStream::connect(("127.0.0.1", health)).await.unwrap();
    check.write_all(get("/health").as_bytes()).await.unwrap();
    assert_eq!(status(&read_all(&mut check).await), "200");

    proxy.activate(&plain).unwrap();
    assert_eq!(status(&read_all(&mut running).await), "200");
    for port in [extra, health] {
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
    }
    assert_eq!(status(&proxy.get("/").await), "200");
}
