//! Answers of backends kept in memory, only where the backend allows it (ADR-0032).
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use common::{Proxy, plain_config, read_all};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// Numbers its answers, so that a kept answer shows by its number. The path names the
/// headers of the answer.
async fn backend() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let answers = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let size = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..size]).into_owned();
            let path = request.split(' ').nth(1).unwrap_or_default();
            let head = match path {
                "/private" => "Cache-Control: private, max-age=60",
                "/cookie" => "Cache-Control: max-age=60\r\nSet-Cookie: id=1",
                "/unmarked" => "Cache-Control: public",
                "/no-store" => "Cache-Control: no-store, max-age=60",
                "/short" => "Cache-Control: max-age=1",
                "/agent" => "Cache-Control: max-age=60\r\nVary: User-Agent",
                "/page" => "Cache-Control: max-age=60\r\nContent-Type: text/html",
                _ => "Cache-Control: max-age=60",
            };
            let number = answers.fetch_add(1, Ordering::Relaxed);
            let body = format!("answer {number} ").repeat(200);
            let response = format!(
                "HTTP/1.1 200 OK\r\n{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;
        }
    });
    address
}

fn proxy(backend: SocketAddr, settings: &str) -> Proxy {
    let config = plain_config(backend).replace(
        "listeners = [\"http\"]\n",
        &format!("listeners = [\"http\"]\n{settings}\n"),
    );
    Proxy::start(&config, Limits::default())
}

/// The number of the answer, `None` without a body.
async fn ask(proxy: &Proxy, method: &str, path: &str, headers: &str) -> (String, Option<usize>) {
    let mut stream = proxy.connect().await;
    let request = format!("{method} {path} HTTP/1.0\r\nHost: example.com\r\n{headers}\r\n");
    stream.write_all(request.as_bytes()).await.unwrap();
    let response = read_all(&mut stream).await;
    let (head, body) = response.split_once("\r\n\r\n").unwrap();
    let number = body
        .strip_prefix("answer ")
        .and_then(|rest| rest.split(' ').next()?.parse().ok());
    (head.to_lowercase(), number)
}

async fn number(proxy: &Proxy, path: &str, headers: &str) -> usize {
    ask(proxy, "GET", path, headers).await.1.unwrap()
}

#[tokio::test]
async fn marked_answers_are_kept() {
    let proxy = proxy(backend().await, "cache = true");
    let first = number(&proxy, "/kept", "").await;
    assert_eq!(number(&proxy, "/kept", "").await, first);
    let (head, body) = ask(&proxy, "HEAD", "/kept", "").await;
    assert!(head.starts_with("http/1.0 200"), "{head}");
    assert!(head.contains("age: "), "{head}");
    assert_eq!(body, None);

    assert_ne!(number(&proxy, "/kept?other", "").await, first);
    assert_ne!(
        number(&proxy, "/kept", "Accept-Encoding: gzip\r\n").await,
        first
    );
    proxy.clear_cache();
    assert_ne!(number(&proxy, "/kept", "").await, first);
}

#[tokio::test]
async fn personal_and_unmarked_answers_are_not_kept() {
    let proxy = proxy(backend().await, "cache = true");
    for path in ["/private", "/cookie", "/unmarked", "/no-store", "/agent"] {
        let first = number(&proxy, path, "").await;
        assert_ne!(number(&proxy, path, "").await, first, "{path}");
    }
    let first = number(&proxy, "/kept", "").await;
    for headers in [
        "Authorization: Basic YTpi\r\n",
        "Cookie: id=1\r\n",
        "Range: bytes=0-10\r\n",
        "Cache-Control: no-cache\r\n",
    ] {
        assert_ne!(number(&proxy, "/kept", headers).await, first, "{headers}");
    }
    let first = number(&proxy, "/fresh", "Authorization: Basic YTpi\r\n").await;
    assert_ne!(number(&proxy, "/fresh", "").await, first);
}

#[tokio::test]
async fn answers_expire() {
    let proxy = proxy(backend().await, "cache = true");
    let first = number(&proxy, "/short", "").await;
    assert_eq!(number(&proxy, "/short", "").await, first);
    tokio::time::sleep(Duration::from_millis(2100)).await;
    assert_ne!(number(&proxy, "/short", "").await, first);
}

#[tokio::test]
async fn nothing_is_kept_without_the_setting_or_after_a_change() {
    let backend = backend().await;
    let proxy_without = proxy(backend, "");
    let first = number(&proxy_without, "/kept", "").await;
    assert_ne!(number(&proxy_without, "/kept", "").await, first);

    let mut proxy = proxy(backend, "cache = true");
    let first = number(&proxy, "/kept", "").await;
    let config = plain_config(backend).replace(
        "listeners = [\"http\"]\n",
        "listeners = [\"http\"]\ncache = true\n",
    );
    proxy.activate(&config).unwrap();
    assert_ne!(number(&proxy, "/kept", "").await, first);
}

#[tokio::test]
async fn compressed_answers_are_kept_per_coding() {
    let proxy = proxy(backend().await, "cache = true\ncompress_backend = true");
    let (head, _) = ask(&proxy, "GET", "/page", "Accept-Encoding: br\r\n").await;
    assert!(head.contains("content-encoding: br"), "{head}");
    let (again, _) = ask(&proxy, "GET", "/page", "Accept-Encoding: br\r\n").await;
    assert!(again.contains("content-encoding: br"), "{again}");
    assert!(again.contains("age: "), "{again}");
    let first = number(&proxy, "/page", "").await;
    assert_eq!(number(&proxy, "/page", "").await, first);
}
