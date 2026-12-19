//! What the cache needs in memory, compared with its limit. A program of its own, because
//! other tests would change the result.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

mod common;

use std::{fs, net::SocketAddr};

use common::{Proxy, plain_config};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
};

const LIMIT: usize = 64 << 20;
/// The allocator keeps some memory, and the test needs some itself.
const MOST: usize = LIMIT + (32 << 20);

/// In bytes.
fn memory() -> usize {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|line| line.starts_with("VmRSS"));
    let size = line.unwrap().split_whitespace().nth(1).unwrap();
    size.parse::<usize>().unwrap() * 1024
}

/// Answers in a few bytes, with 50 KiB of headers below `/large` and 60 headers below `/many`.
async fn backend() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(serve(BufReader::new(stream)));
        }
    });
    address
}

async fn serve(mut stream: BufReader<TcpStream>) {
    let large = format!("X-Junk: {}\r\n", "x".repeat(50 << 10));
    let many: String = (0..60).map(|i| format!("X-Junk-{i}: {i}\r\n")).collect();
    while let Some(path) = request(&mut stream).await {
        let junk = match path.split('/').nth(1) {
            Some("large") => &*large,
            Some("many") => &*many,
            _ => "",
        };
        let answer = format!(
            "HTTP/1.1 200 OK\r\nCache-Control: max-age=600\r\n{junk}Content-Length: 2\r\n\r\nok"
        );
        stream.write_all(answer.as_bytes()).await.unwrap();
    }
}

/// The path of the next request.
async fn request(stream: &mut BufReader<TcpStream>) -> Option<String> {
    let mut path = None;
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).await.ok()? == 0 {
            return None;
        }
        if line == "\r\n" {
            return path;
        }
        path = path.or_else(|| line.split(' ').nth(1).map(str::to_owned));
    }
}

/// Sends requests over one connection, each for another path.
async fn fill(address: SocketAddr, kind: &str, requests: usize, junk: &str) {
    let mut stream = TcpStream::connect(address).await.unwrap();
    let mut buffer = vec![0; 1 << 16];
    for number in 0..requests {
        let request =
            format!("GET /{kind}/{number} HTTP/1.1\r\nHost: example.com\r\nX-Junk: {junk}\r\n\r\n");
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut end = [0; 6];
        while end != *b"\r\n\r\nok" {
            let size = stream.read(&mut buffer).await.unwrap();
            assert_ne!(size, 0, "{kind} {number}");
            for byte in &buffer[..size] {
                end.rotate_left(1);
                end[5] = *byte;
            }
        }
    }
}

/// Filled with large and many headers, the cache once needed hundreds of MiB, because it only
/// counted the bodies.
#[tokio::test(flavor = "multi_thread")]
async fn the_limit_counts_everything() {
    let config = plain_config(backend().await).replace(
        "listeners = [\"http\"]\n",
        "listeners = [\"http\"]\ncache = true\n",
    );
    let proxy = Proxy::start(&config, Limits::default());
    let before = memory();
    for (kind, requests, junk) in [
        ("large", 3_000, 0),
        ("many", 12_000, 0),
        ("junk", 5_000, 30 << 10),
        ("small", 60_000, 0),
    ] {
        let junk = "x".repeat(junk);
        let parts = (0..8).map(|part| {
            let (junk, kind) = (junk.clone(), format!("{kind}/{part}"));
            let address = proxy.addresses[0];
            tokio::spawn(async move { fill(address, &kind, requests / 8, &junk).await })
        });
        for part in parts.collect::<Vec<_>>() {
            part.await.unwrap();
        }
        let grown = memory().saturating_sub(before);
        println!("{kind}: {} MiB", grown >> 20);
        assert!(grown < MOST, "{kind}: {} MiB", grown >> 20);
    }
}
