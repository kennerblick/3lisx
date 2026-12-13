//! Attacks on HTTP/2 that were possible in NGINX, Apache and other servers. The
//! overview is in docs/KNOWN_ATTACKS.md.
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use common::{
    Backend,
    http2::{
        CONTINUATION, DATA, END_HEADERS, END_STREAM, GOAWAY, HEADERS, PING, RST_STREAM,
        WINDOW_UPDATE, connect, fields, frame, get,
    },
    https::Https,
};
use elisx_proxy::Limits;
use tokio::time::sleep;

const COMPLETE: u8 = END_HEADERS | END_STREAM;
const CANCEL: [u8; 4] = [0, 0, 0, 8];
const LARGEST_WINDOW: [u8; 4] = [0x7f, 0xff, 0xff, 0xff];
const MANY: usize = 5000;

async fn assert_works(https: &Https) {
    let (_, output) = https.curl("a.example", "a.example", &["--http2"]).await;
    assert!(output.ends_with("HTTP/2 200"), "{output}");
}

/// Sends `count` requests, each followed by something that ends it, and returns how
/// many of them reached the backend before the server closed the connection.
async fn requests_before_the_end(what_ends_a_request: impl Fn(u32) -> Vec<u8>) -> usize {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());
    let (mut sender, mut receiver) = connect(&https, &[]).await;
    let request = get("/silent");
    let mut attack = Vec::new();
    for stream in (1..).step_by(2).take(MANY) {
        attack.extend(frame(HEADERS, END_HEADERS, stream, &request));
        attack.extend(what_ends_a_request(stream));
    }
    let sending = tokio::spawn(async move {
        for part in attack.chunks(4096) {
            if !sender.send(part).await {
                return;
            }
        }
        std::future::pending::<()>().await;
    });

    receiver.closed().await;

    sending.abort();
    let requests = backend.requests();
    assert_works(&https).await;
    requests
}

/// CVE-2023-44487 and CVE-2023-45802.
#[tokio::test(flavor = "multi_thread")]
async fn rapid_reset_ends_the_connection() {
    let requests = requests_before_the_end(|stream| frame(RST_STREAM, 0, stream, &CANCEL)).await;
    assert!(requests < MANY / 2, "{requests}");
}

/// CVE-2025-8671: the client makes the server reset the requests.
#[tokio::test(flavor = "multi_thread")]
async fn provoked_resets_end_the_connection() {
    let too_much = |stream| frame(WINDOW_UPDATE, 0, stream, &LARGEST_WINDOW);
    let requests = requests_before_the_end(too_much).await;
    assert!(requests < MANY / 2, "{requests}");
}

/// CVE-2024-27316.
#[tokio::test(flavor = "multi_thread")]
async fn endless_header_ends_the_connection() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());
    let (mut sender, _receiver) = connect(&https, &[]).await;
    assert!(sender.send(&frame(HEADERS, END_STREAM, 1, &get("/"))).await);

    let part = frame(CONTINUATION, 0, 1, &fields(&[("x", &"x".repeat(16_000))]));
    let mut sent = 0;
    while sent < MANY && sender.send(&part).await {
        sent += 1;
    }

    assert!(sent < MANY / 2, "{sent} parts accepted");
    assert_eq!(backend.requests(), 0);
    assert_works(&https).await;
}

/// A few bytes that stand for a header of about 60 MB.
#[tokio::test(flavor = "multi_thread")]
async fn compression_bomb_is_refused() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());
    let (mut sender, mut receiver) = connect(&https, &[]).await;
    let mut block = get("/");
    let mut stored = fields(&[("x", &"x".repeat(4000))]);
    stored[0] = 0x40; // Store the field in the table ...
    block.extend(stored);
    block.extend([0xbe; 12_000]); // ... and repeat it from there.

    sender.send(&frame(HEADERS, COMPLETE, 1, &block)).await;
    while receiver.next().await.is_some_and(|frame| frame.stream != 1) {}

    assert_eq!(backend.requests(), 0);
    assert_works(&https).await;
}

/// CVE-2023-43622. Pings must not count as progress.
#[tokio::test(flavor = "multi_thread")]
async fn client_that_never_accepts_data_is_disconnected() {
    let backend = Backend::start().await;
    let limits = Limits {
        idle: Duration::from_millis(500),
        ..Limits::default()
    };
    let https = Https::start(backend.address, limits);
    let no_window = [0, 4, 0, 0, 0, 0];
    let (mut sender, mut receiver) = connect(&https, &no_window).await;
    sender.send(&frame(HEADERS, COMPLETE, 1, &get("/"))).await;
    let pings = tokio::spawn(async move {
        while sender.send(&frame(PING, 0, 0, &[0; 8])).await {
            sleep(Duration::from_millis(50)).await;
        }
    });

    receiver.closed().await;
    while receiver.next().await.is_some() {}

    pings.await.unwrap();
    assert_eq!(backend.requests(), 1);
}

/// CVE-2021-33193 and other ways to write a second request into the first one.
#[tokio::test(flavor = "multi_thread")]
async fn requests_that_would_split_never_reach_the_backend() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());
    let smuggled = "x\r\n\r\nGET /smuggled HTTP/1.1\r\nhost: a.example\r\n\r\n";
    let in_method = format!("GET / HTTP/1.1\r\nx: {smuggled}");
    let in_path = format!("/ HTTP/1.1\r\nx: {smuggled}");
    let in_name = format!("x: {smuggled}y");
    let request = |method, path, name, value| {
        fields(&[
            (":method", method),
            (":scheme", "https"),
            (":authority", "a.example"),
            (":path", path),
            (name, value),
        ])
    };
    for block in [
        request(&in_method, "/", "x", "y"),
        request("GET /smuggled", "/", "x", "y"),
        request("GET", &in_path, "x", "y"),
        request("GET", "/ /smuggled", "x", "y"),
        request("GET", "/", "x", smuggled),
        request("GET", "/", &in_name, "y"),
        request("GET", "/", "transfer-encoding", "chunked"),
        request("GET", "/", "connection", "close"),
        request("GET", "/", "Upper", "y"),
        request("GET", "/", ":path", "/smuggled"),
        request("GET", "/", "host", "b.example"),
        request("GET", "/", "content-length", "5"),
    ] {
        let (mut sender, mut receiver) = connect(&https, &[]).await;
        sender.send(&frame(HEADERS, COMPLETE, 1, &block)).await;
        while receiver
            .next()
            .await
            .is_some_and(|f| f.stream != 1 && f.kind != GOAWAY)
        {}
        let text = String::from_utf8_lossy(&block).into_owned();
        assert_eq!(backend.requests(), 0, "{text:?}");
    }
    assert_works(&https).await;
}

/// CVE-2026-123007, CVE-2026-138782, CVE-2026-141404 and similar orders of frames
/// that crashed other servers.
#[tokio::test(flavor = "multi_thread")]
async fn strange_frames_do_no_harm() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());
    let request = |stream| frame(HEADERS, END_HEADERS, stream, &get("/"));
    let reset = |stream| frame(RST_STREAM, 0, stream, &CANCEL);
    let long_method = "G".repeat(15_000);
    let late_method = fields(&[
        (":scheme", "https"),
        (":authority", "a.example"),
        (":path", "/"),
        (":method", &long_method),
    ]);
    for frames in [
        vec![
            frame(WINDOW_UPDATE, 0, 0, &LARGEST_WINDOW),
            frame(WINDOW_UPDATE, 0, 0, &LARGEST_WINDOW),
        ],
        vec![request(1), frame(WINDOW_UPDATE, 0, 1, &LARGEST_WINDOW)],
        vec![frame(HEADERS, COMPLETE, 1, &late_method)],
        vec![
            request(1),
            frame(GOAWAY, 0, 0, &[0; 8]),
            reset(1),
            frame(DATA, END_STREAM, 1, b"late"),
        ],
        vec![reset(1)],
        vec![request(1), frame(WINDOW_UPDATE, 0, 1, &[0; 4])],
        vec![frame(DATA, END_STREAM, 1, b"no request")],
        vec![request(1), request(1)],
        vec![request(3), request(1)],
        vec![request(2)],
        vec![request(0)],
        vec![frame(CONTINUATION, END_HEADERS, 1, &get("/"))],
        vec![frame(HEADERS, END_HEADERS | 8, 1, &[255, 0])],
        vec![frame(PING, 0, 0, &[0; 3])],
        vec![frame(0xee, 0xff, 1, &[0xff; 100])],
    ] {
        let (mut sender, _receiver) = connect(&https, &[]).await;
        sender.send(&frames.concat()).await;
        sleep(Duration::from_millis(50)).await;
        assert_works(&https).await;
    }
}
