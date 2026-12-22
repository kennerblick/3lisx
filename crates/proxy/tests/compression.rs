//! Answers of backends, compressed only where a site wants it (ADR-0031).
#![allow(clippy::unwrap_used)]

mod common;

use std::{io::Read, net::SocketAddr, time::Duration};

use common::{Proxy, plain_config};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::{Instant, sleep},
};

const PAGE: &str = "<p>a paragraph of a page that repeats</p>\n";

/// Answers each path with its own kind of page.
async fn backend() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let size = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..size]).into_owned();
            let path = request.split(' ').nth(1).unwrap_or_default();
            let page = PAGE.repeat(50);
            let (head, body) = match path {
                "/small" => ("Content-Type: text/html", PAGE.to_owned()),
                "/picture" => ("Content-Type: image/png", page),
                "/events" => ("Content-Type: text/event-stream", page),
                "/compressed" => ("Content-Type: text/html\r\nContent-Encoding: gzip", page),
                "/kept" => (
                    "Content-Type: text/html\r\nCache-Control: no-transform",
                    page,
                ),
                "/kept-loudly" => (
                    "Content-Type: text/html\r\nCache-Control: public\r\nCache-Control: max-age=1,No-Transform",
                    page,
                ),
                "/private" => ("Content-Type: text/html\r\nCache-Control: Private", page),
                "/no-store" => ("Content-Type: text/html\r\nCache-Control: no-store", page),
                "/cookie" => ("Content-Type: text/html\r\nSet-Cookie: id=1", page),
                _ => (
                    "Content-Type: text/html; charset=utf-8\r\nETag: \"v1\"",
                    page,
                ),
            };
            let response = format!(
                "HTTP/1.1 200 OK\r\n{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
        }
    });
    address
}

/// Head and body. HTTP/1.0, so that the body ends with the connection and has no chunks.
async fn ask(proxy: &Proxy, path: &str, encodings: &str) -> (String, Vec<u8>) {
    let mut stream = proxy.connect().await;
    let request =
        format!("GET {path} HTTP/1.0\r\nHost: example.com\r\nAccept-Encoding: {encodings}\r\n\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    stream.read_to_end(&mut response).await.unwrap();
    let end = response.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
    let head = String::from_utf8_lossy(&response[..end]).to_lowercase();
    (head, response[end + 4..].to_vec())
}

fn proxy(backend: SocketAddr, compresses: bool) -> Proxy {
    let setting = if compresses {
        "compress_backend = true\n"
    } else {
        ""
    };
    let config = plain_config(backend).replace(
        "listeners = [\"http\"]\n",
        &format!("listeners = [\"http\"]\n{setting}"),
    );
    Proxy::start(&config, Limits::default())
}

#[tokio::test]
async fn text_of_backends_is_compressed_if_the_site_wants_it() {
    let backend = backend().await;
    let proxy = proxy(backend, true);

    let (head, body) = ask(&proxy, "/page", "gzip, br").await;
    assert!(head.contains("content-encoding: br"), "{head}");
    assert!(head.contains("vary: accept-encoding"), "{head}");
    assert!(head.contains("etag: w/\"v1\""), "{head}");
    assert!(!head.contains("content-length"), "{head}");
    let mut page = String::new();
    brotli::Decompressor::new(&body[..], 4096)
        .read_to_string(&mut page)
        .unwrap();
    assert_eq!(page, PAGE.repeat(50));

    let (head, body) = ask(&proxy, "/page", "gzip").await;
    assert!(head.contains("content-encoding: gzip"), "{head}");
    let mut page = String::new();
    flate2::read::GzDecoder::new(&body[..])
        .read_to_string(&mut page)
        .unwrap();
    assert_eq!(page, PAGE.repeat(50));

    for path in [
        "/small",
        "/picture",
        "/events",
        "/kept",
        "/kept-loudly",
        "/private",
        "/no-store",
        "/cookie",
    ] {
        let (head, _) = ask(&proxy, path, "gzip, br").await;
        assert!(!head.contains("content-encoding"), "{path}: {head}");
    }
    let (head, _) = ask(&proxy, "/compressed", "gzip, br").await;
    assert!(head.contains("content-encoding: gzip"), "{head}");
    let (head, _) = ask(&proxy, "/page", "identity").await;
    assert!(!head.contains("content-encoding"), "{head}");
}

#[tokio::test]
async fn backends_are_not_compressed_without_the_setting() {
    let backend = backend().await;
    let proxy = proxy(backend, false);
    let (head, body) = ask(&proxy, "/page", "gzip, br").await;
    assert!(!head.contains("content-encoding"), "{head}");
    assert_eq!(body, PAGE.repeat(50).as_bytes());
}

/// Sends a beginning, pauses, then 2,000 single pieces.
async fn dribbling_backend() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut stream, _) = listener.accept().await.unwrap();
        let _ = stream.read(&mut [0; 4096]).await.unwrap();
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nConnection: close\r\n\r\n";
        stream.write_all(head.as_bytes()).await.unwrap();
        stream.write_all(PAGE.as_bytes()).await.unwrap();
        sleep(Duration::from_secs(2)).await;
        stream.set_nodelay(true).unwrap();
        for _ in 0..2000 {
            stream.write_all(PAGE.as_bytes()).await.unwrap();
            sleep(Duration::from_micros(100)).await;
        }
    });
    address
}

#[tokio::test(flavor = "multi_thread")]
async fn many_small_pieces_are_compressed_together_but_arrive_early() {
    for (encoding, most) in [("br", 2_000), ("gzip", 4_000)] {
        let proxy = proxy(dribbling_backend().await, true);
        let start = Instant::now();
        let mut stream = proxy.connect().await;
        let request =
            format!("GET / HTTP/1.0\r\nHost: example.com\r\nAccept-Encoding: {encoding}\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = Vec::new();
        let body_at = |response: &[u8]| {
            let end = response.windows(4).position(|w| w == b"\r\n\r\n")?;
            (response.len() > end + 4).then_some(end + 4)
        };
        while body_at(&response).is_none() {
            assert_ne!(stream.read_buf(&mut response).await.unwrap(), 0);
        }
        assert!(start.elapsed() < Duration::from_secs(1), "{encoding}");
        stream.read_to_end(&mut response).await.unwrap();

        let body = &response[body_at(&response).unwrap()..];
        println!("{encoding}: {} bytes", body.len());
        assert!(body.len() < most, "{encoding}: {} bytes", body.len());
        let mut page = String::new();
        let unpacked = match encoding {
            "br" => brotli::Decompressor::new(body, 4096).read_to_string(&mut page),
            _ => flate2::read::GzDecoder::new(body).read_to_string(&mut page),
        };
        unpacked.unwrap();
        assert_eq!(page, PAGE.repeat(2001), "{encoding}");
    }
}
