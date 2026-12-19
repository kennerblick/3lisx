//! Several backend servers of which some fail.
//!
//! Every test uses its own loopback addresses, so that no other test can get the
//! port of a stopped server.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU16, AtomicUsize, Ordering},
    },
    time::Duration,
};

use common::{Backend, Proxy, balanced_config, status};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{sleep, timeout},
};

const POST: &str = "POST / HTTP/1.1\r\nHost: example.com\r\nContent-Length: 5\r\n\
                    Connection: close\r\n\r\nhello";

fn short_pause() -> Limits {
    Limits {
        backend_pause: Duration::from_millis(200),
        ..Limits::default()
    }
}

async fn stopped_server(ip: &str) -> SocketAddr {
    Backend::start_at((ip, 0)).await.address
}

async fn eventually(what: &str, condition: impl AsyncFn() -> bool) {
    let waiting = async {
        while !condition().await {
            sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(10), waiting)
        .await
        .unwrap_or_else(|_| unreachable!("{what} did not happen"));
}

#[tokio::test]
async fn request_with_body_moves_to_the_next_server() {
    let stopped = stopped_server("127.0.1.1").await;
    let working = Backend::start().await;
    let config = balanced_config(&[stopped, working.address]);
    let proxy = Proxy::start(&config, Limits::default());

    for _ in 0..4 {
        let response = proxy.exchange(POST).await;
        assert_eq!(status(&response), "200");
        assert!(response.contains("body: 5 bytes"), "{response}");
    }
    assert_eq!(working.requests(), 4);
}

#[tokio::test]
async fn all_servers_fail_and_one_returns() {
    let first = stopped_server("127.0.2.1").await;
    let second = stopped_server("127.0.2.2").await;
    let proxy = Proxy::start(&balanced_config(&[first, second]), Limits::default());
    for _ in 0..3 {
        assert_eq!(status(&proxy.get("/").await), "502");
    }

    let _returned = Backend::start_at(second).await;

    assert_eq!(status(&proxy.get("/").await), "200");
}

/// Accepts requests and closes the connection instead of answering.
async fn server_without_answers(requests: Arc<AtomicUsize>) -> SocketAddr {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = socket.accept().await {
            if stream.read(&mut [0; 1024]).await.unwrap() > 0 {
                requests.fetch_add(1, Ordering::SeqCst);
            }
        }
    });
    address
}

#[tokio::test]
async fn request_that_was_sent_is_never_repeated() {
    let requests = Arc::new(AtomicUsize::new(0));
    let servers = [
        server_without_answers(requests.clone()).await,
        server_without_answers(requests.clone()).await,
    ];
    let proxy = Proxy::start(&balanced_config(&servers), Limits::default());

    for sent in 1..=4 {
        assert_eq!(status(&proxy.exchange(POST).await), "502");
        assert_eq!(requests.load(Ordering::SeqCst), sent);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn server_fails_and_returns_under_load() {
    const CLIENTS: usize = 8;
    let steady = Backend::start().await;
    let unsteady = Backend::start_at("127.0.3.1:0").await;
    let address = unsteady.address;
    let config = balanced_config(&[steady.address, address]);
    let proxy = Arc::new(Proxy::start(&config, short_pause()));
    let done = Arc::new(AtomicBool::new(false));
    let clients: Vec<_> = (0..CLIENTS)
        .map(|_| {
            let (proxy, done) = (proxy.clone(), done.clone());
            tokio::spawn(async move {
                let (mut sent, mut failed) = (0, 0);
                while !done.load(Ordering::Relaxed) {
                    sent += 1;
                    failed += usize::from(status(&proxy.exchange(POST).await) != "200");
                }
                (sent, failed)
            })
        })
        .collect();

    eventually("load", async || unsteady.requests() > 20).await;
    let before = unsteady.requests.clone();
    drop(unsteady);
    let reached = steady.requests();
    eventually("takeover", async || steady.requests() > reached + 50).await;
    let returned = Backend::start_at(address).await;
    eventually("return", async || returned.requests() > 20).await;
    done.store(true, Ordering::Relaxed);

    let (mut sent, mut failed) = (0, 0);
    for client in clients {
        let result = client.await.unwrap();
        sent += result.0;
        failed += result.1;
    }
    // Requests that were on their way when the server failed. A client can be hit
    // twice, because the proxy may not have noticed yet that a connection ended.
    assert!(failed <= 2 * CLIENTS, "{failed} of {sent} requests failed");
    let received = steady.requests() + returned.requests() + before.load(Ordering::SeqCst);
    assert!(
        (sent - failed..=sent).contains(&received),
        "{sent} sent, {failed} failed, {received} received"
    );
}

/// Answers its check with the status that is set at the moment, and other requests
/// with 200. Counts only the latter.
async fn server_with_check(check_status: Arc<AtomicU16>, requests: Arc<AtomicUsize>) -> SocketAddr {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = socket.accept().await {
            let mut request = [0; 1024];
            let _ = stream.read(&mut request).await.unwrap();
            let status = if request.starts_with(b"GET /health ") {
                check_status.load(Ordering::SeqCst)
            } else {
                requests.fetch_add(1, Ordering::SeqCst);
                200
            };
            let response =
                format!("HTTP/1.1 {status} X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            stream.write_all(response.as_bytes()).await.unwrap();
        }
    });
    address
}

#[tokio::test]
async fn server_with_a_failed_check_is_skipped_until_it_passes() {
    let check_status = Arc::new(AtomicU16::new(503));
    let requests = Arc::new(AtomicUsize::new(0));
    let checked = server_with_check(check_status.clone(), requests.clone()).await;
    let always_passing = Arc::new(AtomicU16::new(204));
    let working = server_with_check(always_passing, Arc::default()).await;
    let config = balanced_config(&[checked, working]).replace(
        "[[site]]",
        "[upstream.check]\npath = \"/health\"\nstatus = 204\ninterval_seconds = 1\n[[site]]",
    );
    let proxy = Proxy::start(&config, Limits::default());
    let is_used = async || {
        let before = requests.load(Ordering::SeqCst);
        for _ in 0..4 {
            assert_eq!(status(&proxy.get("/").await), "200");
        }
        requests.load(Ordering::SeqCst) > before
    };

    eventually("exclusion", async || !is_used().await).await;
    check_status.store(204, Ordering::SeqCst);
    eventually("return", is_used).await;
    check_status.store(503, Ordering::SeqCst);
    eventually("exclusion", async || !is_used().await).await;
}

/// A server whose answers nobody reads to the end sees a failure for each check, and one that
/// never ends must not keep 3lisx busy.
#[tokio::test]
async fn answers_to_checks_are_read_to_a_limit() {
    for (parts, is_read) in [(4, true), (300, false)] {
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let config = balanced_config(&[socket.local_addr().unwrap()])
            .replace("[[site]]", "[upstream.check]\npath = \"/health\"\n[[site]]");
        let _proxy = Proxy::start(&config, Limits::default());
        let (mut stream, _) = socket.accept().await.unwrap();
        let mut request = [0; 1024];
        let length = stream.read(&mut request).await.unwrap();
        let request = String::from_utf8_lossy(&request[..length]).into_owned();
        assert!(request.contains("connection: close\r\n"), "{request}");

        let length = parts * 1000;
        let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\n\r\n");
        stream.write_all(head.as_bytes()).await.unwrap();
        let mut sent = Ok(());
        for _ in 0..parts {
            // So that the parts do not arrive together with the head.
            sleep(Duration::from_millis(1)).await;
            sent = stream.write_all(&[b'x'; 1000]).await;
            if sent.is_err() {
                break;
            }
        }
        let end = match sent {
            Ok(()) => stream.read(&mut [0; 1]).await,
            Err(e) => Err(e),
        };
        assert_eq!(end.is_ok(), is_read, "{parts} parts: {end:?}");
    }
}
