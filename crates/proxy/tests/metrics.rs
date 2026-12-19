#![allow(clippy::unwrap_used)]

mod common;

use common::{Backend, Proxy, balanced_config, get, https::Https, status};
use elisx_proxy::Limits;
use tokio::{io::AsyncWriteExt, net::TcpStream};

const PUBLIC: &str = "[health]\naddress = \"127.0.0.1:0\"\nmetrics = true\n";

async fn metrics(proxy: &Proxy) -> String {
    let mut stream = TcpStream::connect(*proxy.addresses.last().unwrap())
        .await
        .unwrap();
    stream.write_all(get("/metrics").as_bytes()).await.unwrap();
    common::read_all(&mut stream).await
}

#[track_caller]
fn assert_line(text: &str, line: &str) {
    assert!(text.lines().any(|l| l == line), "{line} in:\n{text}");
}

#[tokio::test]
async fn figures_follow_the_requests() {
    let (backend, stopped) = (
        Backend::start().await,
        Backend::start_at("127.0.4.1:0").await,
    );
    let config = balanced_config(&[backend.address, stopped.address]) + PUBLIC;
    let proxy = Proxy::start(&config, Limits::default());
    let server = stopped.address;
    let state =
        |up| format!("elisx_backend_up{{upstream=\"app\",server=\"http://{server}\"}} {up}");
    assert_line(&metrics(&proxy).await, &state(1));

    drop(stopped);
    for _ in 0..3 {
        proxy.get("/").await;
    }
    proxy.get("/old").await;
    proxy
        .exchange("GET / HTTP/1.1\r\nHost: made-up.example\r\nConnection: close\r\n\r\n")
        .await;

    let text = metrics(&proxy).await;
    for line in [
        "elisx_requests_total{listener=\"http\",site=\"example.com\",upstream=\"app\",status=\"2xx\"} 3",
        "elisx_requests_total{listener=\"http\",site=\"example.com\",upstream=\"\",status=\"3xx\"} 1",
        "elisx_requests_total{listener=\"http\",site=\"\",upstream=\"\",status=\"4xx\"} 1",
        "elisx_request_duration_seconds_count{listener=\"http\",site=\"example.com\"} 4",
        "elisx_connections_refused_total 0",
        &state(0),
        "# EOF",
    ] {
        assert_line(&text, line);
    }
    assert!(!text.contains("made-up"), "{text}");
}

#[tokio::test]
async fn figures_are_only_public_on_request() {
    let backend = Backend::start().await;
    let plain = balanced_config(&[backend.address]);
    let private = plain.clone() + &PUBLIC.replace("true", "false");
    let mut proxy = Proxy::start(&private, Limits::default());
    proxy.get("/").await;
    assert_eq!(status(&metrics(&proxy).await), "404");

    // Figures from before the change are included.
    proxy.activate(&(plain + PUBLIC)).unwrap();
    let text = metrics(&proxy).await;
    assert_eq!(status(&text), "200");
    assert!(text.contains("application/openmetrics-text"), "{text}");
    assert!(text.contains("status=\"2xx\"} 1\n"), "{text}");
}

#[tokio::test]
async fn certificates_and_key_exchange_are_shown() {
    let backend = Backend::start().await;
    let mut https = Https::start(backend.address, Limits::default());
    https
        .proxy
        .activate(&(https.config.clone() + PUBLIC))
        .unwrap();

    let figures = metrics(&https.proxy).await;
    assert!(
        !figures.contains("elisx_tls_handshakes_total{"),
        "{figures}"
    );
    for (group, name) in [("X25519", "X25519"), ("X25519MLKEM768", "X25519MLKEM768")] {
        let (success, _) = https
            .curl("a.example", "a.example", &["--curves", group])
            .await;
        assert!(success, "{group}");
        let line = format!("elisx_tls_handshakes_total{{version=\"TLSv1_3\",group=\"{name}\"}} 1");
        assert_line(&metrics(&https.proxy).await, &line);
    }

    // The certificates of rcgen end with the year 4095.
    let line = "elisx_certificate_expiry_timestamp_seconds{certificate=\"a.example\"} 67090118400";
    assert_line(&metrics(&https.proxy).await, line);
}
