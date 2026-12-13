//! Answers of a compromised backend. They must neither harm 3lisx nor turn into
//! additional answers for clients. The overview is in docs/KNOWN_ATTACKS.md.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Proxy, get, plain_config, status};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

/// Sends `answer` to every request, then `filler` for ever, if there is one.
async fn proxy_for(answer: &str, filler: &'static str) -> Proxy {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    let answer = answer.to_owned();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = socket.accept().await {
            let answer = answer.clone();
            tokio::spawn(async move {
                let _ = stream.read(&mut [0; 4096]).await;
                let mut sent = stream.write_all(answer.as_bytes()).await;
                while !filler.is_empty() && sent.is_ok() {
                    sent = stream.write_all(filler.as_bytes()).await;
                }
            });
        }
    });
    Proxy::plain(address, Limits::default())
}

/// CVE-2022-37436, CVE-2023-38709, CVE-2024-24795 and CVE-2026-33523.
#[tokio::test]
async fn malformed_answers_give_502() {
    for head in [
        "no HTTP",
        "HTTP/1.1 200 OK\rInjected: 1\r\nContent-Length: 0",
        "HTTP/1.1 200 OK\0\r\nContent-Length: 0",
        "HTTP/1.1 999999 OK\r\nContent-Length: 0",
        "HTTP/1.1 200 OK\r\nX: a\rInjected: 1\r\nContent-Length: 0",
        "HTTP/1.1 200 OK\r\nX: a\0b\r\nContent-Length: 0",
        "HTTP/1.1 200 OK\r\nX y: a\r\nContent-Length: 0",
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Length: 6",
        "HTTP/1.1 200 OK\r\nContent-Length: 5x",
        "HTTP/1.1 200 OK\r\nContent-Length: -5",
        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: x\r\nConnection: upgrade",
    ] {
        let proxy = proxy_for(&format!("{head}\r\n\r\n"), "").await;
        let response = proxy.get("/").await;
        assert_eq!(status(&response), "502", "{head:?}");
        assert!(!response.to_lowercase().contains("injected"), "{response}");
    }
    let proxy = proxy_for("HTTP/1.1 200 OK\r\nInjected: 1\r\nContent-", "").await;
    assert_eq!(status(&proxy.get("/").await), "502");
}

#[tokio::test]
async fn endless_header_gives_502() {
    for filler in ["X: y\r\n", "x"] {
        let proxy = proxy_for("HTTP/1.1 200 OK\r\nX: ", filler).await;
        assert_eq!(status(&proxy.get("/").await), "502", "{filler:?}");
    }
}

#[tokio::test]
async fn ambiguous_length_is_resolved() {
    let proxy = proxy_for(
        "HTTP/1.1 200 OK\r\nContent-Length: 50\r\nTransfer-Encoding: chunked\r\n\r\n\
         2\r\nok\r\n0\r\n\r\n",
        "",
    )
    .await;
    let response = proxy.get("/").await;
    assert_eq!(status(&response), "200");
    assert!(!response.contains("content-length: 50"), "{response}");
}

#[tokio::test]
async fn additional_answer_reaches_nobody() {
    let one = |body: &str| format!("HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\n{body}");
    let proxy = proxy_for(&(one("good") + &one("evil")), "").await;

    // Over one connection and over several.
    let request = "GET / HTTP/1.1\r\nHost: example.com\r\n\r\n";
    let several = proxy.exchange(&(request.repeat(3) + &get("/"))).await;
    assert_eq!(several.matches("good").count(), 4, "{several}");
    assert!(!several.contains("evil"), "{several}");
    for _ in 0..4 {
        let response = proxy.get("/").await;
        assert!(response.ends_with("good"), "{response}");
    }
}

/// CVE-2026-1642 (NGINX): plain text in place of the TLS handshake.
#[tokio::test]
async fn plain_text_from_an_https_backend_is_refused() {
    let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = socket.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = socket.accept().await {
            let answer = b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\ninjected";
            let _ = stream.write_all(answer).await;
        }
    });
    let config = plain_config(address).replace("http://127", "https://127");
    let proxy = Proxy::start(&config, Limits::default());

    let response = proxy.get("/").await;

    assert_eq!(status(&response), "502");
    assert!(!response.contains("injected"), "{response}");
}
