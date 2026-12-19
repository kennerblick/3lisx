//! A small site on this machine, surveyed like a real one.
#![allow(clippy::unwrap_used, clippy::panic)]

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use elisx_survey::{Settings, survey};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

const START: &str = r#"<a href="/a">a</a> <a href="/shop.php">shop</a>
    <a href="/private/x">x</a> <a href="https://other.example/">other</a>
    <a href="/a#part">again</a> <a href="/login">login</a> <a href="/old">old</a>"#;

fn answer(path: &str) -> String {
    let (head, body) = match path {
        "/robots.txt" => (
            "200 OK\r\nContent-Type: text/plain",
            "User-agent: *\nDisallow: /private\n",
        ),
        "/" => (
            "200 OK\r\nContent-Type: text/html\r\nServer: nginx/1.28.0",
            START,
        ),
        "/a" => (
            "200 OK\r\nContent-Type: text/html\r\nSet-Cookie: id=1\r\nCache-Control: max-age=60",
            "<script>new WebSocket('wss://' + location.host)</script>",
        ),
        "/shop.php" => (
            "200 OK\r\nContent-Type: text/html\r\nX-Powered-By: PHP/8.4",
            "",
        ),
        "/login" => (
            "401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"",
            "",
        ),
        "/old" => ("301 Moved Permanently\r\nLocation: /new/page", ""),
        "/new/page" => ("200 OK\r\nContent-Type: text/html", "<p>new</p>"),
        _ => ("404 Not Found", ""),
    };
    format!(
        "HTTP/1.1 {head}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

async fn site() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = vec![0; 4096];
            let size = stream.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..size]).into_owned();
            assert!(request.contains("user-agent: 3lisx-survey"), "{request}");
            let path = request.split(' ').nth(1).unwrap_or_default().to_owned();
            let _ = stream.write_all(answer(&path).as_bytes()).await;
        }
    });
    format!("http://{address}/")
}

fn quickly() -> Settings {
    Settings {
        most_pages: 200,
        pause: Duration::ZERO,
        patience: Duration::from_mins(1),
    }
}

/// Answers every request with this, and counts them.
async fn server(answer: String) -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(AtomicUsize::new(0));
    let requests = count.clone();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            requests.fetch_add(1, Ordering::Relaxed);
            let mut request = vec![0; 4096];
            let _ = stream.read(&mut request).await;
            let _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    (port, count)
}

fn page(body: &str) -> String {
    let length = body.len();
    format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {length}\r\n\
         Connection: close\r\n\r\n{body}"
    )
}

#[tokio::test]
async fn other_ports_of_the_host_are_not_asked() {
    let (internal, asked) = server(page("secret")).await;
    let body = format!(
        "<a href='http://127.0.0.1:{internal}/'></a> <a href='https://127.0.0.1:{internal}/'></a>"
    );
    let (port, _) = server(page(&body)).await;
    let report = survey(&format!("http://127.0.0.1:{port}/"), &quickly()).await;
    assert_eq!(report.unwrap().pages, 1);
    let redirect = format!(
        "HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{internal}/\r\nContent-Length: 0\r\n\r\n"
    );
    let (port, _) = server(redirect).await;
    let report = survey(&format!("http://127.0.0.1:{port}/"), &quickly()).await;
    assert_eq!(report.unwrap().pages, 1);
    assert_eq!(asked.load(Ordering::Relaxed), 0);
}

#[tokio::test]
async fn a_survey_ends() {
    let links: String = (0..20_000)
        .map(|n| format!("<a href='/{n}'></a>"))
        .collect();
    let (port, _) = server(page(&links)).await;
    let start = format!("http://127.0.0.1:{port}/");
    let settings = Settings {
        patience: Duration::ZERO,
        ..quickly()
    };
    let report = survey(&start, &settings)
        .await
        .unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(report.pages, 0);
    assert!(report.limit_reached);

    // Only the first page answers.
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let start = format!("http://{}/", listener.local_addr().unwrap());
    tokio::spawn(async move {
        let mut number = 0;
        while let Ok((mut stream, _)) = listener.accept().await {
            number += 1;
            let mut request = vec![0; 4096];
            let _ = stream.read(&mut request).await;
            if number <= 2 {
                let _ = stream.write_all(page(&links).as_bytes()).await;
            }
        }
    });
    let report = survey(&start, &quickly()).await.unwrap();
    assert_eq!((report.pages, report.unreachable), (1, 199));
    assert!(report.limit_reached);
}

#[tokio::test]
async fn a_site_is_surveyed() {
    let report = survey(&site().await, &quickly()).await.unwrap();
    let ids: Vec<&str> = report.findings.iter().map(|f| f.rule.id).collect();
    assert_eq!(
        ids,
        [
            "server-login",
            "cookies",
            "php",
            "rewrites",
            "cacheable",
            "websocket"
        ]
    );
    assert_eq!(report.pages, 6, "/, a, shop.php, login, old, new/page");
    assert_eq!(report.left_out, 1);
    assert_eq!(report.server.as_deref(), Some("nginx/1.28.0"));
    assert!(!report.limit_reached);
    let php = &report.findings[2];
    assert_eq!(php.count, 1, "the link and the header of the same page");
}

#[tokio::test]
async fn the_number_of_pages_is_limited() {
    let settings = Settings {
        most_pages: 2,
        ..quickly()
    };
    let report = survey(&site().await, &settings).await.unwrap();
    assert_eq!(report.pages, 2);
    assert!(report.limit_reached);
}

#[tokio::test]
async fn an_unreachable_site_is_an_error() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    drop(listener);
    assert!(
        survey(&format!("http://{address}/"), &quickly())
            .await
            .is_err()
    );
    assert!(survey("ftp://example.com/", &quickly()).await.is_err());
}

#[tokio::test]
async fn links_are_not_remembered_without_end() {
    // The same answer is also the one for `/robots.txt`, so that only one page is asked for.
    let links: String = (0..20_000)
        .map(|n| format!("<a href='/p{n}'></a>"))
        .collect();
    let body = format!("User-agent: *\nDisallow: /p\n\n{links}");
    let (port, _) = server(page(&body)).await;
    let report = survey(&format!("http://127.0.0.1:{port}/"), &quickly()).await;
    let report = report.unwrap();
    assert_eq!((report.pages, report.left_out), (1, 9_999));
    assert!(report.limit_reached);
}
