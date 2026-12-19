//! HTTPS with both HTTP versions, with curl as an independent client.
#![allow(clippy::unwrap_used)]

mod common;

use std::process::Stdio;

use common::{
    Backend,
    https::{Https, create_certificate, create_expired_certificate},
    load, read_all, status,
};
use elisx_proxy::Limits;
use tokio::{io::AsyncWriteExt, process::Command};

#[tokio::test(flavor = "multi_thread")]
async fn both_http_versions_reach_the_backend() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());

    for (option, version) in [("--http1.1", "HTTP/1.1 200"), ("--http2", "HTTP/2 200")] {
        let options = [option, "--data", "hello"];
        let (success, output) = https.curl("a.example", "a.example", &options).await;
        assert!(success && output.ends_with(version), "{output}");
        assert!(output.contains("POST /path\n"), "{output}");
        assert!(output.contains("x-forwarded-proto: https\n"), "{output}");
        assert!(output.contains("body: 5 bytes\n"), "{output}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn certificate_follows_the_server_name() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());

    for host in ["a.example", "b.example"] {
        assert!(https.curl(host, host, &[]).await.0, "{host}");
    }
    assert!(!https.curl("a.example", "b.example", &[]).await.0);
    assert!(
        !https
            .curl("c.example", "a.example", &["--insecure"])
            .await
            .0
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn host_must_match_the_server_name() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());

    for option in ["--http1.1", "--http2"] {
        let options = [option, "--header", "Host: b.example"];
        let (_, output) = https.curl("a.example", "a.example", &options).await;
        assert!(output.ends_with(" 421"), "{output}");
    }
    assert_eq!(backend.requests(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn activation_loads_renewed_certificates() {
    let backend = Backend::start().await;
    let mut https = Https::start(backend.address, Limits::default());

    create_certificate(&https.directory, "a.example");
    assert!(!https.curl("a.example", "a.example", &[]).await.0);
    https.proxy.activate(&https.config).unwrap();
    assert!(https.curl("a.example", "a.example", &[]).await.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn connections_do_not_survive_a_change_of_protocol() {
    let backend = Backend::start().await;
    let mut https = Https::start(backend.address, Limits::default());
    let address = https.proxy.addresses[0];
    let plain = https
        .config
        .replace("\"https\"\n            [[up", "\"http\"\n            [[up");
    assert_ne!(plain, https.config);

    https.proxy.activate(&plain).unwrap();
    assert_eq!(https.proxy.addresses[0], address);
    let mut idle = https.proxy.connect().await;
    let request = "GET / HTTP/1.1\r\nHost: a.example\r\nConnection: close\r\n\r\n";
    assert_eq!(status(&https.proxy.exchange(request).await), "200");

    https.proxy.activate(&https.config).unwrap();
    assert_eq!(read_all(&mut idle).await, "");
    assert!(https.curl("a.example", "a.example", &[]).await.0);
}

/// Asks `host` with OpenSSL, storing (`-sess_out`) or offering (`-sess_in`) a session.
async fn openssl(https: &Https, host: &str, session: &str) -> String {
    let mut client = Command::new("openssl")
        .args(["s_client", "-ign_eof", "-servername", host, "-connect"])
        .arg(https.proxy.addresses[0].to_string())
        .arg(session)
        .arg(https.directory.join("session"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let request = format!("GET / HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n");
    let mut input = client.stdin.take().unwrap();
    input.write_all(request.as_bytes()).await.unwrap();
    let output = client.wait_with_output().await.unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// As in CVE-2025-23419 (NGINX) and CVE-2025-23048 (Apache).
#[tokio::test(flavor = "multi_thread")]
async fn session_of_one_site_is_worthless_for_another() {
    let backend = Backend::start().await;
    let https = Https::start(backend.address, Limits::default());

    let first = openssl(&https, "a.example", "-sess_out").await;
    assert!(first.contains("New, TLSv1.3"), "{first}");
    assert!(first.contains("Max Early Data: 0"), "{first}");

    let same_site = openssl(&https, "a.example", "-sess_in").await;
    assert!(same_site.contains("Reused, TLSv1.3"), "{same_site}");

    // A session can only be used once, so this needs a new one.
    openssl(&https, "a.example", "-sess_out").await;
    let other_site = openssl(&https, "b.example", "-sess_in").await;
    assert!(other_site.contains("New, TLSv1.3"), "{other_site}");
}

/// An attacker who can write to the directory exchanges the files right after the check.
#[tokio::test(flavor = "multi_thread")]
async fn certificates_are_used_as_they_were_checked() {
    let backend = Backend::start().await;
    let mut https = Https::start(backend.address, Limits::default());
    let checked = https.directory.join("checked");
    std::fs::copy(https.directory.join("a.example"), &checked).unwrap();
    let (config, certificates) = load(&https.config);

    create_certificate(&https.directory, "a.example");
    https.proxy.activate_loaded(&config, &certificates).unwrap();
    assert!(https.curl("a.example", "checked", &[]).await.0);
    assert!(!https.curl("a.example", "a.example", &[]).await.0);
}

#[tokio::test(flavor = "multi_thread")]
async fn certificates_that_failed_the_check_are_not_activated() {
    let backend = Backend::start().await;
    let mut https = Https::start(backend.address, Limits::default());
    let good = https.directory.join("good");
    std::fs::copy(https.directory.join("a.example"), &good).unwrap();

    create_expired_certificate(&https.directory, "a.example");
    let config = https.config.clone();
    let error = https.proxy.activate(&config).unwrap_err();
    assert!(error.contains("has not passed the checks"), "{error}");
    let (config, _) = load(&https.config);
    let nothing = elisx_tls::LoadedCertificates::default();
    assert!(https.proxy.activate_loaded(&config, &nothing).is_err());
    assert!(https.curl("a.example", "good", &[]).await.0);
}
