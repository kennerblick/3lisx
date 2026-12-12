//! HTTPS with both HTTP versions, with curl as an independent client.
#![allow(clippy::unwrap_used)]

mod common;

use std::{fs, path::PathBuf};

use common::{Backend, Proxy};
use elisx_proxy::Limits;
use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P384_SHA384};
use tokio::process::Command;

struct Https {
    proxy: Proxy,
    directory: PathBuf,
}

impl Https {
    /// `a.example` and `b.example` each have their own certificate.
    fn start(backend: &Backend) -> Self {
        let port = backend.address.port();
        let directory = std::env::temp_dir().join(format!("elisx-https-{port}"));
        fs::create_dir(&directory).unwrap();
        let mut config = format!(
            r#"
            version = 1
            [[listener]]
            name = "https"
            address = "127.0.0.1:0"
            protocol = "https"
            [[upstream]]
            name = "app"
            servers = ["http://{}"]
            "#,
            backend.address
        );
        for host in ["a.example", "b.example"] {
            let key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
            let certificate = CertificateParams::new(vec![host.into()])
                .unwrap()
                .self_signed(&key)
                .unwrap();
            let (chain, key_file) = (
                directory.join(host),
                directory.join(format!("{host}.private")),
            );
            fs::write(&chain, certificate.pem()).unwrap();
            fs::write(&key_file, key.serialize_pem()).unwrap();
            config += &format!(
                r#"
                [[certificate]]
                name = "{host}"
                chain = {chain:?}
                key = {key_file:?}
                [[site]]
                hosts = ["{host}"]
                listeners = ["https"]
                certificate = "{host}"
                [[site.route]]
                path = "/"
                upstream = "app"
                "#
            );
        }
        Self {
            proxy: Proxy::start(&config, Limits::default()),
            directory,
        }
    }

    /// Returns curl's success and its output: body, HTTP version and status.
    async fn curl(&self, host: &str, trusted: &str, options: &[&str]) -> (bool, String) {
        let port = self.proxy.addresses[0].port();
        let output = Command::new("curl")
            .args(["--silent", "--max-time", "20"])
            .args(["--write-out", "HTTP/%{http_version} %{http_code}"])
            .args(["--resolve", &format!("{host}:{port}:127.0.0.1")])
            .arg("--cacert")
            .arg(self.directory.join(trusted))
            .args(options)
            .arg(format!("https://{host}:{port}/path"))
            .output()
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.success(), text)
    }
}

impl Drop for Https {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn both_http_versions_reach_the_backend() {
    let backend = Backend::start().await;
    let https = Https::start(&backend);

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
    let https = Https::start(&backend);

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
    let https = Https::start(&backend);

    for option in ["--http1.1", "--http2"] {
        let options = [option, "--header", "Host: b.example"];
        let (_, output) = https.curl("a.example", "a.example", &options).await;
        assert!(output.ends_with(" 421"), "{output}");
    }
    assert_eq!(backend.requests(), 0);
}
