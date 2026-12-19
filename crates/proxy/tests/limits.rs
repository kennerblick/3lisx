#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use common::{Backend, Proxy, get, plain_config, read_all, status};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpSocket, TcpStream},
    time::{sleep, timeout},
};

const SHORT: Duration = Duration::from_millis(300);

#[tokio::test]
async fn slow_request_header_ends_the_connection() {
    let backend = Backend::start().await;
    let limits = Limits {
        request_header: SHORT,
        ..Limits::default()
    };
    let proxy = Proxy::plain(backend.address, limits);

    proxy.exchange("GET / HTTP/1.1\r\nHost: exam").await;

    assert_eq!(backend.requests(), 0);
}

#[tokio::test]
async fn stalled_upload_ends_the_connection() {
    let backend = Backend::start().await;
    let limits = Limits {
        idle: SHORT,
        ..Limits::default()
    };
    let proxy = Proxy::plain(backend.address, limits);

    let response = proxy
        .exchange("POST / HTTP/1.1\r\nHost: example.com\r\nContent-Length: 9\r\n\r\nabc")
        .await;

    assert_ne!(status(&response), "200");
}

#[tokio::test]
async fn slow_but_steady_upload_succeeds() {
    let backend = Backend::start().await;
    let limits = Limits {
        idle: SHORT,
        backend_response: SHORT,
        ..Limits::default()
    };
    let proxy = Proxy::plain(backend.address, limits);

    let mut stream = proxy.connect().await;
    let head =
        "POST / HTTP/1.1\r\nHost: example.com\r\nContent-Length: 8\r\nConnection: close\r\n\r\n";
    stream.write_all(head.as_bytes()).await.unwrap();
    for _ in 0..8 {
        sleep(SHORT / 3).await;
        stream.write_all(b"x").await.unwrap();
    }

    assert!(read_all(&mut stream).await.contains("body: 8 bytes"));
}

#[tokio::test]
async fn silent_backend_gives_504() {
    let backend = Backend::start().await;
    let limits = Limits {
        backend_response: SHORT,
        ..Limits::default()
    };
    let proxy = Proxy::plain(backend.address, limits);

    assert_eq!(status(&proxy.get("/silent").await), "504");
}

#[tokio::test]
async fn client_that_stops_reading_is_disconnected() {
    let backend = Backend::start().await;
    let limits = Limits {
        idle: SHORT,
        ..Limits::default()
    };
    let proxy = Proxy::plain(backend.address, limits);

    let mut stream = proxy.connect().await;
    stream.write_all(get("/big").as_bytes()).await.unwrap();
    // The server gives a stalled connection five more seconds to say goodbye.
    sleep(SHORT + Duration::from_secs(6)).await;

    assert!(read_all(&mut stream).await.len() < common::BIG);
}

#[tokio::test]
async fn oversized_header_is_refused() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());

    let filler = "x".repeat(70 * 1024);
    let request = format!("GET / HTTP/1.1\r\nHost: example.com\r\nX-Big: {filler}\r\n\r\n");
    let mut stream = proxy.connect().await;
    // The server may close before it has read everything.
    let _ = stream.write_all(request.as_bytes()).await;
    read_all(&mut stream).await;

    assert_eq!(backend.requests(), 0);
}

#[tokio::test]
async fn connections_beyond_the_limit_wait() {
    let backend = Backend::start().await;
    let limits = Limits {
        connections: 1,
        ..Limits::default()
    };
    let proxy = Proxy::plain(backend.address, limits);

    let first = proxy.connect().await;
    sleep(SHORT).await;
    let mut second = proxy.connect().await;
    second.write_all(get("/").as_bytes()).await.unwrap();
    let mut byte = [0];
    assert!(timeout(SHORT, second.read(&mut byte)).await.is_err());

    drop(first);
    assert!(read_all(&mut second).await.contains("GET /\n"));
}

#[tokio::test]
async fn running_requests_finish_on_shutdown() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());

    let mut idle = proxy.connect().await;
    let mut busy = proxy.connect().await;
    busy.write_all(get("/slow").as_bytes()).await.unwrap();
    sleep(Duration::from_millis(100)).await;
    proxy.stop().await;

    assert_eq!(status(&read_all(&mut busy).await), "200");
    assert_eq!(read_all(&mut idle).await, "");
}

async fn connect_from(address: &str, proxy: &Proxy) -> TcpStream {
    let socket = TcpSocket::new_v4().unwrap();
    socket
        .bind(format!("{address}:0").parse().unwrap())
        .unwrap();
    socket.connect(proxy.addresses[0]).await.unwrap()
}

/// Asks over a connection that stays open. `None` if the server closes it.
async fn ask(proxy: &Proxy, from: &str) -> Option<TcpStream> {
    let mut stream = connect_from(from, proxy).await;
    let request = b"GET / HTTP/1.1\r\nHost: example.com\r\n\r\n";
    // The server may already have closed the connection.
    let _ = stream.write_all(request).await;
    let mut answer = [0; 1024];
    match stream.read(&mut answer).await {
        Ok(length) if length > 0 => Some(stream),
        _ => None,
    }
}

#[tokio::test]
async fn one_client_cannot_use_all_connections() {
    let (greedy, other) = ("127.0.0.1", "127.0.0.2");
    let backend = Backend::start().await;
    let with_limit = |limit| {
        plain_config(backend.address) + &format!("[limits]\nconnections_per_client = {limit}")
    };
    let mut proxy = Proxy::start(&with_limit(2), Limits::default());

    let first = ask(&proxy, greedy).await.unwrap();
    let _second = ask(&proxy, greedy).await.unwrap();
    assert!(ask(&proxy, greedy).await.is_none());
    assert!(ask(&proxy, other).await.is_some());

    drop(first);
    sleep(SHORT).await;
    let _third = ask(&proxy, greedy).await.unwrap();
    assert!(ask(&proxy, greedy).await.is_none());

    proxy.activate(&with_limit(3)).unwrap();
    assert!(ask(&proxy, greedy).await.is_some());
}

#[tokio::test]
async fn one_client_cannot_send_requests_without_end() {
    let (greedy, other) = ("127.0.0.1", "127.0.0.2");
    let backend = Backend::start().await;
    let unlimited = plain_config(backend.address);
    let limited = unlimited.replace(
        "[[site]]",
        "[[site]]\nlimit = { requests_per_second = 1, burst = 3 }",
    );
    let mut proxy = Proxy::start(&limited, Limits::default());
    let request = async |proxy: &Proxy, from| {
        let mut stream = connect_from(from, proxy).await;
        stream.write_all(get("/").as_bytes()).await.unwrap();
        read_all(&mut stream).await
    };

    for _ in 0..3 {
        assert_eq!(status(&request(&proxy, greedy).await), "200");
    }
    let refused = request(&proxy, greedy).await;
    assert_eq!(status(&refused), "429");
    assert!(refused.contains("retry-after: 1\r\n"), "{refused}");
    assert_eq!(backend.requests(), 3);
    assert_eq!(status(&request(&proxy, other).await), "200");

    sleep(Duration::from_millis(1100)).await;
    assert_eq!(status(&request(&proxy, greedy).await), "200");

    proxy.activate(&unlimited).unwrap();
    for _ in 0..5 {
        assert_eq!(status(&request(&proxy, greedy).await), "200");
    }
}

#[tokio::test]
async fn large_bodies_are_refused() {
    const MIB: usize = 1 << 20;
    const CHUNKED: &str = "Transfer-Encoding: chunked";
    let backend = Backend::start().await;
    let by_default = plain_config(backend.address);
    let small = by_default.replace("[[site]]", "[[site]]\nmax_body_mib = 1");
    let mut proxy = Proxy::start(&small, Limits::default());
    let upload = async |proxy: &Proxy, header: &str, body: &str| {
        let head = "POST / HTTP/1.1\r\nHost: example.com\r\nConnection: close";
        proxy
            .exchange(&format!("{head}\r\n{header}\r\n\r\n{body}"))
            .await
    };
    let content_length = |length: usize| format!("Content-Length: {length}");
    let allowed = "x".repeat(MIB);

    let response = upload(&proxy, &content_length(MIB), &allowed).await;
    assert!(response.contains("body: 1048576 bytes"), "{response}");
    let chunk = format!("{MIB:x}\r\n{allowed}\r\n");
    let response = upload(&proxy, CHUNKED, &format!("{chunk}0\r\n\r\n")).await;
    assert!(response.contains("body: 1048576 bytes"), "{response}");
    let response = upload(&proxy, CHUNKED, &format!("{chunk}1\r\nx\r\n")).await;
    assert_eq!(status(&response), "413");

    let before = backend.requests();
    let response = upload(&proxy, &content_length(MIB + 1), "").await;
    assert_eq!(status(&response), "413");
    proxy.activate(&by_default).unwrap();
    let response = upload(&proxy, &content_length(100 * MIB + 1), "").await;
    assert_eq!(status(&response), "413");
    assert_eq!(backend.requests(), before);
}

/// The answer is complete, so nobody has to wait for a body that will not be used.
#[tokio::test]
async fn connection_ends_if_the_body_of_an_answered_request_is_missing() {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());
    for (start, expected) in [
        ("POST / HTTP/1.1\r\nHost: other.com", "421"),
        ("POST /../ HTTP/1.1\r\nHost: example.com", "400"),
        ("POST /old HTTP/1.1\r\nHost: example.com", "307"),
        ("TRACE / HTTP/1.1\r\nHost: example.com", "501"),
    ] {
        for length in ["Content-Length: 1000000", "Transfer-Encoding: chunked"] {
            for expect in ["", "\r\nExpect: 100-continue"] {
                let request = format!("{start}\r\n{length}{expect}\r\n\r\n");
                let asked = Instant::now();
                let response = proxy.exchange(&request).await;
                assert_eq!(status(&response), expected, "{request}");
                assert!(asked.elapsed() < Duration::from_secs(2), "{request}");
            }
        }
    }
    assert_eq!(backend.requests(), 0);
}
