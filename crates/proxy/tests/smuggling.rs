//! Requests whose end could be understood in two ways.
#![allow(clippy::unwrap_used)]

mod common;

use common::{Backend, Proxy, status};
use elisx_proxy::Limits;

const SMUGGLED: &str = "0\r\n\r\nGET /smuggled HTTP/1.1\r\nHost: example.com\r\n\r\n";

async fn send(headers: &str, body: &str) -> (String, usize) {
    let backend = Backend::start().await;
    let proxy = Proxy::plain(backend.address, Limits::default());
    let request = format!("POST / HTTP/1.1\r\nHost: example.com\r\n{headers}\r\n\r\n{body}");
    let response = proxy.exchange(&request).await;
    (response, backend.requests())
}

#[tokio::test]
async fn ambiguous_length_is_refused() {
    for headers in [
        "Content-Length: 5\r\nContent-Length: 6",
        "Content-Length: 5, 6",
        "Content-Length: +5",
        "Content-Length: -5",
        "Content-Length: 5x",
        "Content-Length : 5",
        "Transfer-Encoding: xchunked",
        "Transfer-Encoding: chunked, identity",
        "Transfer-Encoding : chunked",
        "X: y\r\n Transfer-Encoding: chunked",
        "X: y\rTransfer-Encoding: chunked",
    ] {
        let (response, requests) = send(headers, SMUGGLED).await;
        assert_eq!(status(&response), "400", "{headers:?}");
        assert_eq!(requests, 0, "{headers:?}");
    }
}

#[tokio::test]
async fn nothing_is_read_after_a_chunked_request() {
    for headers in [
        "Transfer-Encoding: chunked",
        "Content-Length: 5\r\nTransfer-Encoding: chunked",
        "Transfer-Encoding: chunked\r\nContent-Length: 5",
    ] {
        let (response, requests) = send(headers, SMUGGLED).await;
        assert_eq!(status(&response), "200", "{headers:?}");
        assert!(response.contains("body: 0 bytes"), "{response}");
        assert!(!response.contains("content-length: 5"), "{response}");
        assert_eq!(requests, 1, "{headers:?}");
    }
}

#[tokio::test]
async fn malformed_chunks_are_refused() {
    let headers = "Transfer-Encoding: chunked\r\nConnection: close";
    for body in [
        "zz\r\nhello\r\n0\r\n\r\n",
        "-5\r\nhello\r\n0\r\n\r\n",
        "3\r\nhello\r\n0\r\n\r\n",
        "fffffffffffffffff\r\nhello\r\n0\r\n\r\n",
    ] {
        let (response, _) = send(headers, body).await;
        assert_eq!(status(&response), "400", "{body:?}");
    }
}

#[tokio::test]
async fn valid_chunks_are_accepted() {
    let headers = "Transfer-Encoding: chunked\r\nConnection: close";
    let (response, _) = send(headers, "5\r\nhello\r\n0\r\n\r\n").await;
    assert!(response.contains("body: 5 bytes"), "{response}");
}
