//! WebSocket connections. What they carry does not matter to 3lisx, so these
//! tests send plain text.
#![allow(clippy::unwrap_used)]

mod common;

use std::{net::SocketAddr, time::Duration};

use common::{Proxy, get, http2::connect_tls, https::Https, plain_config, read_all, status};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::mpsc,
    time::{Instant, sleep, timeout},
};

const SHORT: Duration = Duration::from_millis(300);
const ACCEPT: &str = "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
     Sec-WebSocket-Accept: y\r\n\r\n";

fn handshake(host: &str) -> String {
    format!(
        "GET /chat HTTP/1.1\r\nHost: {host}\r\nConnection: keep-alive, Upgrade\r\n\
         Upgrade: websocket\r\nSec-WebSocket-Key: x\r\nOrigin: https://{host}\r\n\r\n"
    )
}

/// Gives `answer` to every request and then returns everything it receives. The
/// heads of the requests and what follows them are also sent to the channel.
async fn backend(answer: &'static str) -> (SocketAddr, mpsc::UnboundedReceiver<String>) {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let (sender, receiver) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = socket.accept().await {
            let sender = sender.clone();
            tokio::spawn(async move {
                let _ = sender.send(read_head(&mut stream).await);
                let _ = stream.write_all(answer.as_bytes()).await;
                let mut buffer = vec![0; 64 * 1024];
                while let Ok(length @ 1..) = stream.read(&mut buffer).await {
                    let _ = sender.send(String::from_utf8_lossy(&buffer[..length]).into());
                    let _ = stream.write_all(&buffer[..length]).await;
                }
            });
        }
    });
    (address, receiver)
}

async fn read_head(stream: &mut (impl AsyncRead + Unpin)) -> String {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        match timeout(Duration::from_secs(10), stream.read_u8())
            .await
            .unwrap()
        {
            Ok(byte) => head.push(byte),
            Err(_) => break,
        }
    }
    String::from_utf8(head).unwrap().to_lowercase()
}

async fn expect(stream: &mut (impl AsyncRead + Unpin), text: &str) {
    let mut received = vec![0; text.len()];
    let reading = stream.read_exact(&mut received);
    timeout(Duration::from_secs(10), reading)
        .await
        .unwrap()
        .unwrap();
    assert!(received == text.as_bytes());
}

/// Connects through the proxy and checks that messages arrive.
async fn open(proxy: &Proxy) -> TcpStream {
    let mut stream = proxy.connect().await;
    switch(&mut stream, "example.com").await;
    stream
}

async fn switch(stream: &mut (impl AsyncRead + AsyncWrite + Unpin), host: &str) {
    stream.write_all(handshake(host).as_bytes()).await.unwrap();
    let head = read_head(stream).await;
    assert_eq!(status(&head), "101", "{head}");
    for header in [
        "upgrade: websocket",
        "connection: upgrade",
        "sec-websocket-accept: y",
    ] {
        assert!(head.contains(header), "{head}");
    }
    stream.write_all(b"hello").await.unwrap();
    expect(stream, "hello").await;
}

#[tokio::test]
async fn messages_pass_in_both_directions() {
    let (address, mut received) = backend(ACCEPT).await;
    let proxy = Proxy::plain(address, Limits::default());

    let mut stream = open(&proxy).await;

    let head = received.recv().await.unwrap();
    for header in [
        "get /chat http/1.1\r\n",
        "host: example.com\r\n",
        "upgrade: websocket\r\n",
        "connection: upgrade\r\n",
        "sec-websocket-key: x\r\n",
        "origin: https://example.com\r\n",
        "x-forwarded-for: 127.0.0.1\r\n",
    ] {
        assert!(head.contains(header), "{header:?} in {head}");
    }
    let large = "x".repeat(5_000_000);
    let (mut reading, mut writing) = stream.split();
    let (sent, ()) = tokio::join!(
        writing.write_all(large.as_bytes()),
        expect(&mut reading, &large)
    );
    sent.unwrap();

    // Both sides learn that the other one has finished.
    stream.shutdown().await.unwrap();
    assert_eq!(read_all(&mut stream).await, "");
}

#[tokio::test]
async fn backend_may_speak_first() {
    let answer = format!("{ACCEPT}welcome").leak();
    let (address, _received) = backend(answer).await;
    let proxy = Proxy::plain(address, Limits::default());
    let mut stream = proxy.connect().await;
    let early = handshake("example.com") + "early";
    stream.write_all(early.as_bytes()).await.unwrap();

    assert_eq!(status(&read_head(&mut stream).await), "101");
    expect(&mut stream, "welcomeearly").await;
}

#[tokio::test(flavor = "multi_thread")]
async fn messages_pass_through_tls() {
    let (address, _received) = backend(ACCEPT).await;
    let https = Https::start(address, Limits::default());
    let mut stream = connect_tls(&https, "http/1.1").await;
    switch(&mut stream, "a.example").await;
}

/// As in CVE-2019-17567 (Apache), where a tunnel was opened without agreement.
#[tokio::test]
async fn nothing_passes_without_agreement() {
    for (request, answer, expected) in [
        (
            handshake("example.com"),
            "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n",
            "403",
        ),
        (
            handshake("example.com"),
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: h2c\r\nConnection: upgrade\r\n\r\n",
            "502",
        ),
        (
            handshake("example.com").replace("Upgrade: websocket", "Upgrade: h2c"),
            ACCEPT,
            "502",
        ),
        (
            handshake("example.com").replace("GET", "POST"),
            ACCEPT,
            "502",
        ),
    ] {
        let (address, mut received) = backend(answer).await;
        let proxy = Proxy::plain(address, Limits::default());
        let mut stream = proxy.connect().await;
        stream.write_all(request.as_bytes()).await.unwrap();
        assert_eq!(status(&read_head(&mut stream).await), expected, "{request}");

        let head = received.recv().await.unwrap();
        let passed_on = request.contains("GET") && request.contains("Upgrade: websocket");
        assert_eq!(head.contains("upgrade"), passed_on, "{head}");

        let _ = stream.write_all(b"smuggled").await;
        assert!(timeout(SHORT, received.recv()).await.is_err(), "{request}");
    }
}

#[tokio::test]
async fn only_silent_connections_end() {
    let (address, _received) = backend(ACCEPT).await;
    let limits = Limits {
        idle: SHORT / 3,
        websocket_idle: SHORT,
        ..Limits::default()
    };
    let proxy = Proxy::plain(address, limits);
    let mut stream = open(&proxy).await;

    for _ in 0..6 {
        sleep(SHORT / 2).await;
        stream.write_all(b"ping").await.unwrap();
        expect(&mut stream, "ping").await;
    }
    let silence = Instant::now();
    assert_eq!(read_all(&mut stream).await, "");
    assert!(silence.elapsed() >= SHORT / 2);
}

#[tokio::test]
async fn connections_survive_a_reload_but_not_a_shutdown() {
    let (address, _received) = backend(ACCEPT).await;
    let mut proxy = Proxy::plain(address, Limits::default());
    let mut stream = open(&proxy).await;

    proxy.activate(&plain_config(address)).unwrap();
    stream.write_all(b"still here").await.unwrap();
    expect(&mut stream, "still here").await;

    let start = Instant::now();
    proxy.stop().await;
    assert!(start.elapsed() < Duration::from_secs(5));
    assert_eq!(read_all(&mut stream).await, "");
}

/// Somebody took the site away or protected it, so nobody may go on using it.
#[tokio::test]
async fn connections_end_with_the_route_that_allowed_them() {
    let (address, _received) = backend(ACCEPT).await;
    let plain = plain_config(address);
    let (other, _received_too) = backend(ACCEPT).await;
    let login = r#"
        [[login]]
        name = "people"
        upstream = "app"
        path = "/verify"
        "#;
    for (name, changed) in [
        ("other host", plain.replace("example.com", "other.example")),
        (
            "other path",
            plain.replace("path = \"/\"", "path = \"/elsewhere\""),
        ),
        (
            "other backend",
            plain.replace(&address.to_string(), &other.to_string()),
        ),
        (
            "login of the site",
            plain.replace("listeners = [", "login = \"people\"\nlisteners = [") + login,
        ),
        (
            "login of the route",
            plain.replace("path = \"/\"", "path = \"/\"\nlogin = \"people\"") + login,
        ),
    ] {
        assert_ne!(plain, changed, "{name}");
        let mut proxy = Proxy::plain(address, Limits::default());
        let mut stream = open(&proxy).await;
        proxy.activate(&changed).unwrap();
        assert_eq!(read_all(&mut stream).await, "", "{name}");
    }
}

/// The first request asks for another route and is refused.
#[tokio::test]
async fn connection_belongs_to_the_last_request() {
    let (address, _received) = backend(ACCEPT).await;
    let mut proxy = Proxy::plain(address, Limits::default());
    let mut stream = proxy.connect().await;
    let refused = handshake("example.com").replace("/chat", "/old");
    stream.write_all(refused.as_bytes()).await.unwrap();
    assert_eq!(status(&read_head(&mut stream).await), "307");
    switch(&mut stream, "example.com").await;

    proxy.activate(&plain_config(address)).unwrap();
    stream.write_all(b"still here").await.unwrap();
    expect(&mut stream, "still here").await;
}

#[tokio::test]
async fn websocket_counts_as_a_connection() {
    let (address, _received) = backend(ACCEPT).await;
    let config = plain_config(address) + "[limits]\nconnections_per_client = 1";
    let proxy = Proxy::start(&config, Limits::default());
    let stream = open(&proxy).await;

    let mut second = proxy.connect().await;
    let _ = second.write_all(get("/old").as_bytes()).await;
    assert_eq!(read_all(&mut second).await, "");

    drop(stream);
    sleep(SHORT).await;
    assert_eq!(status(&proxy.get("/old").await), "307");
}

#[tokio::test]
async fn websocket_occupies_the_backend_until_it_ends() {
    let (address, _received) = backend(ACCEPT).await;
    let limit = "name = \"app\"\nmax_requests = 1\nmax_waiting = 0";
    let config = plain_config(address).replace("name = \"app\"", limit);
    let proxy = Proxy::start(&config, Limits::default());
    let stream = open(&proxy).await;
    assert_eq!(status(&proxy.get("/").await), "503");

    drop(stream);
    sleep(SHORT).await;
    open(&proxy).await;
}
