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
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::{Instant, sleep, timeout},
};

const SLOW: Duration = Duration::from_millis(500);
const SLOWER: Duration = Duration::from_millis(1500);

/// Numbers its answers, so that a kept answer shows by its number. The path names the
/// headers of the answer.
async fn backend() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let answers = Arc::new(AtomicUsize::new(0));
    tokio::spawn(async move {
        loop {
            let (stream, _) = listener.accept().await.unwrap();
            tokio::spawn(answer(stream, answers.clone()));
        }
    });
    address
}

async fn answer(mut stream: TcpStream, answers: Arc<AtomicUsize>) {
    let mut request = vec![0; 4096];
    let size = stream.read(&mut request).await.unwrap();
    let request = String::from_utf8_lossy(&request[..size]).into_owned();
    let path = request.split(' ').nth(1).unwrap_or_default();
    let head = match path {
        "/private" | "/slow-private" => "Cache-Control: private, max-age=60",
        "/shouted-private" => "Cache-Control: Private, max-age=60",
        "/shouted-no-store" => "Cache-Control: max-age=60\r\nCache-Control: NO-STORE",
        "/shouted-no-cache" => "Cache-Control: max-age=60, No-Cache",
        "/unreadable" => "Cache-Control: max-age=60\r\nCache-Control: private=\"ä\"",
        "/pragma" => "Pragma: No-Cache\r\nExpires: Fri, 01 Jan 2100 00:00:00 GMT",
        "/cookie" => "Cache-Control: max-age=60\r\nSet-Cookie: id=1",
        "/unmarked" => "Cache-Control: public",
        "/no-store" => "Cache-Control: no-store, max-age=60",
        "/short" => "Cache-Control: max-age=1",
        "/agent" => "Cache-Control: max-age=60\r\nVary: User-Agent",
        "/page" => "Cache-Control: max-age=60\r\nContent-Type: text/html",
        "/twice" => "Cache-Control: max-age=60\r\nX-Policy: one\r\nX-Policy: two",
        _ => "Cache-Control: max-age=60",
    };
    let number = answers.fetch_add(1, Ordering::Relaxed);
    match path {
        "/slow" => sleep(SLOW).await,
        "/slow-private" => sleep(SLOWER).await,
        _ => {}
    }
    let body = format!("answer {number} ").repeat(200);
    let response = format!(
        "HTTP/1.1 200 OK\r\n{head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes()).await;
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

/// An internal and a public address often have the same port, but never the same site.
#[tokio::test]
async fn sites_for_the_same_host_share_no_answers() {
    let site = |listener: &str, upstream: &str| {
        format!(
            "[[site]]\nhosts = [\"example.com\"]\nlisteners = [\"{listener}\"]\ncache = true\n\
             [[site.route]]\npath = \"/\"\nupstream = \"{upstream}\"\n"
        )
    };
    let part = |name: &str, backend: SocketAddr| {
        format!(
            "[[listener]]\nname = \"{name}\"\naddress = \"127.0.0.1:0\"\nprotocol = \"http\"\n\
             [[upstream]]\nname = \"{name}\"\nservers = [\"http://{backend}\"]\n"
        )
    };
    let internal = backend().await;
    let config = [
        "version = 1\n".into(),
        part("internal", internal),
        part("public", backend().await),
        site("internal", "internal"),
        site("public", "public"),
    ];
    let mut proxy = Proxy::start(&config.concat(), Limits::default());
    // The backends number their answers. The internal one is ahead.
    for path in ["/1", "/2", "/3"] {
        number(&proxy, path, "").await;
    }
    assert_eq!(number(&proxy, "/kept", "").await, 3);
    assert_eq!(number(&proxy, "/kept", "").await, 3);
    proxy.addresses.swap(0, 1);
    assert_eq!(number(&proxy, "/kept", "").await, 0);
}

#[tokio::test]
async fn personal_and_unmarked_answers_are_not_kept() {
    let proxy = proxy(backend().await, "cache = true");
    for path in [
        "/private",
        "/shouted-private",
        "/shouted-no-store",
        "/shouted-no-cache",
        "/unreadable",
        "/pragma",
        "/cookie",
        "/unmarked",
        "/no-store",
        "/agent",
    ] {
        let first = number(&proxy, path, "").await;
        assert_ne!(number(&proxy, path, "").await, first, "{path}");
    }
    let first = number(&proxy, "/kept", "").await;
    for headers in [
        "Authorization: Basic YTpi\r\n",
        "Cookie: id=1\r\n",
        "Range: bytes=0-10\r\n",
        "Cache-Control: no-cache\r\n",
        "Cache-Control: No-Cache\r\n",
        "Pragma: no-cache\r\n",
        "Content-Length: 4\r\n\r\nbody",
    ] {
        assert_ne!(number(&proxy, "/kept", headers).await, first, "{headers}");
    }
    let first = number(&proxy, "/fresh", "Authorization: Basic YTpi\r\n").await;
    assert_ne!(number(&proxy, "/fresh", "").await, first);
    // A backend may look at the body, and others would get the answer to it.
    let first = number(&proxy, "/body", "Content-Length: 4\r\n\r\nbody").await;
    assert_ne!(number(&proxy, "/body", "").await, first);
}

#[tokio::test]
async fn codings_are_compared_byte_by_byte() {
    let proxy = proxy(backend().await, "cache = true");
    let mut numbers = Vec::new();
    for unreadable in [0xfe, 0xff] {
        let mut stream = proxy.connect().await;
        let mut request = b"GET /kept HTTP/1.0\r\nHost: example.com\r\nAccept-Encoding: ".to_vec();
        request.push(unreadable);
        request.extend(b"\r\n\r\n");
        stream.write_all(&request).await.unwrap();
        let response = read_all(&mut stream).await;
        numbers.push(response.split_once("\r\n\r\n").unwrap().1.to_owned());
    }
    assert!(numbers[0].starts_with("answer "));
    assert_ne!(numbers[0], numbers[1]);
}

#[tokio::test]
async fn kept_answers_have_all_headers() {
    let proxy = proxy(backend().await, "cache = true");
    for _ in 0..2 {
        let (head, _) = ask(&proxy, "GET", "/twice", "").await;
        assert!(
            head.contains("x-policy: one") && head.contains("x-policy: two"),
            "{head}"
        );
    }
}

/// The numbers of many answers to the same question at the same time.
async fn stampede(proxy: &Arc<Proxy>, path: &'static str) -> Vec<usize> {
    let mut clients = JoinSet::new();
    for _ in 0..20 {
        let proxy = proxy.clone();
        clients.spawn(async move { number(&proxy, path, "").await });
    }
    let mut numbers = clients.join_all().await;
    numbers.sort_unstable();
    numbers.dedup();
    numbers
}

#[tokio::test]
async fn many_at_once_ask_the_backend_once() {
    let proxy = Arc::new(proxy(backend().await, "cache = true"));
    assert_eq!(stampede(&proxy, "/slow").await, [0]);
}

#[tokio::test]
async fn waiting_gives_nobody_the_answer_of_another() {
    let proxy = Arc::new(proxy(backend().await, "cache = true"));
    assert_eq!(stampede(&proxy, "/slow-private").await.len(), 20);
    // From now on it is known that waiting is in vain.
    let start = Instant::now();
    assert_eq!(stampede(&proxy, "/slow-private").await.len(), 20);
    assert!(start.elapsed() < SLOWER * 2, "{:?}", start.elapsed());
}

#[tokio::test]
async fn a_client_that_leaves_or_does_not_read_delays_others_only_briefly() {
    let proxy = proxy(backend().await, "cache = true");
    let request = b"GET /slow HTTP/1.0\r\nHost: example.com\r\n\r\n";
    let mut gone = proxy.connect().await;
    gone.write_all(request).await.unwrap();
    sleep(SLOW / 5).await;
    let start = Instant::now();
    let other = ask(&proxy, "GET", "/slow", "");
    let (_, (_, number)) = tokio::join!(
        async {
            sleep(SLOW / 5).await;
            drop(gone);
        },
        other
    );
    assert!(number.is_some());
    assert!(
        start.elapsed() < Duration::from_secs(4),
        "{:?}",
        start.elapsed()
    );
}

#[tokio::test]
async fn answers_from_before_the_clearing_are_not_kept() {
    let proxy = Arc::new(proxy(backend().await, "cache = true"));
    let early = {
        let proxy = proxy.clone();
        tokio::spawn(async move { number(&proxy, "/slow", "").await })
    };
    sleep(SLOW / 2).await;
    proxy.clear_cache();
    let early = timeout(SLOW * 4, early).await.unwrap().unwrap();
    assert_ne!(number(&proxy, "/slow", "").await, early);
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
