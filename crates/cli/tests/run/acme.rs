//! Automatic certificates with Pebble, the test authority of Let's Encrypt.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Command, Stdio},
    thread::sleep,
    time::Duration,
};

use crate::common::{Running, create_certificate, free_port};

const DAY: u32 = 24 * 3600;

struct Pebble {
    process: Child,
    management_port: u16,
}

impl Pebble {
    /// Uses the certificate that 3lisx trusts.
    fn start(directory: &Path, port: u16, challenge_port: u16, lifetime: u32) -> Self {
        let management_port = free_port();
        let (chain, key) = (
            directory.join("localhost"),
            directory.join("localhost.private"),
        );
        let config = serde_json::json!({ "pebble": {
            "listenAddress": format!("127.0.0.1:{port}"),
            "managementListenAddress": format!("127.0.0.1:{management_port}"),
            "certificate": chain,
            "privateKey": key,
            "httpPort": challenge_port,
            "tlsPort": challenge_port,
            "retryAfter": { "authz": 1, "order": 1 },
            "keyAlgorithm": "ecdsa",
            "profiles": {
                "default": { "description": "", "validityPeriod": lifetime }
            }
        }});
        let file = directory.join("pebble.json");
        fs::write(&file, config.to_string()).unwrap();
        let process = Command::new("pebble")
            .arg("-config")
            .arg(file)
            .env("PEBBLE_VA_NOSLEEP", "1")
            .stdout(Stdio::null())
            .spawn();
        assert!(process.is_ok(), "pebble is missing, see docs/TESTING.md");
        let mut process = process.unwrap();
        sleep(Duration::from_secs(1));
        assert!(process.try_wait().unwrap().is_none(), "pebble has ended");
        Self {
            process,
            management_port,
        }
    }

    /// From now on, the authority advises to renew this certificate at once.
    fn advise_renewal(&self, certificate: &str) {
        let window = r#"{"suggestedWindow":
            {"start": "2020-01-01T00:00:00Z", "end": "2020-01-02T00:00:00Z"}}"#;
        let body = serde_json::json!({ "Certificate": certificate, "ARIResponse": window });
        let port = self.management_port;
        let status = Command::new("curl")
            .args(["--silent", "--fail", "--insecure", "--data"])
            .arg(body.to_string())
            .arg(format!("https://localhost:{port}/set-renewal-info/"))
            .status();
        assert!(status.unwrap().success());
    }
}

impl Drop for Pebble {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

struct Site {
    server: Running,
    http: u16,
    https: u16,
}

impl Site {
    fn start(authority: u16) -> Self {
        let (http, https) = (free_port(), free_port());
        let server = Running::start(&format!("acme-{http}"), |directory| {
            create_certificate(directory, "localhost");
            config(&directory.join("storage"), authority, http, https)
        });
        Self {
            server,
            http,
            https,
        }
    }

    /// The certificate that clients see, `None` if the handshake is refused.
    fn certificate(&self) -> Option<String> {
        let output = Command::new("curl")
            .args(["--silent", "--insecure", "--write-out", "%{certs}"])
            .arg(format!("https://localhost:{}/", self.https))
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        output.status.success().then_some(text)
    }

    fn http_works(&self) -> bool {
        let url = format!("http://localhost:{}/", self.http);
        let status = Command::new("curl")
            .args(["--silent", "--fail", &url])
            .status();
        status.unwrap().success()
    }
}

fn config(storage: &Path, authority: u16, http: u16, https: u16) -> String {
    format!(
        r#"
        version = 1
        [acme]
        directory = "https://localhost:{authority}/dir"
        terms_of_service_agreed = true
        storage = {storage:?}
        [[certificate]]
        name = "site"
        acme = true
        [[listener]]
        name = "http"
        address = "127.0.0.1:{http}"
        protocol = "http"
        [[listener]]
        name = "https"
        address = "127.0.0.1:{https}"
        protocol = "https"
        tls_profile = "strict"
        [[site]]
        hosts = ["localhost"]
        listeners = ["http", "https"]
        certificate = "site"
        [[site.route]]
        path = "/"
        redirect = "https://example.com/"
        "#
    )
}

/// The server certificate without its issuers.
fn stored_certificate(storage: &Path) -> String {
    let home = fs::read_dir(storage).unwrap().next().unwrap().unwrap();
    let pem = fs::read_to_string(home.path().join("certificates/site.pem")).unwrap();
    let end = "-----END CERTIFICATE-----\n";
    let start = pem.find("-----BEGIN CERTIFICATE-----").unwrap();
    let length = pem[start..].find(end).unwrap() + end.len();
    pem[start..start + length].into()
}

/// No other user can read anything below the directory.
fn assert_private(directory: &Path) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "{path:?}");
        if path.is_dir() {
            assert_private(&path);
        }
    }
}

#[test]
fn https_is_refused_without_a_certificate() {
    let mut site = Site::start(free_port());
    site.server.wait_for("certificate failed");
    assert!(site.http_works());
    assert_eq!(site.certificate(), None);
}

#[test]
fn certificate_is_obtained_renewed_and_kept() {
    let authority = free_port();
    let mut site = Site::start(authority);
    site.server.wait_for("certificate failed");
    let directory = site.server.directory.clone();
    let pebble = Pebble::start(&directory, authority, site.http, 24);

    // A reload does not wait for the next attempt.
    site.server.signal("HUP");
    site.server.wait_for("certificates activated");
    let first = site.certificate().unwrap();
    assert!(first.contains("Pebble"));
    assert_private(&directory.join("storage"));

    site.server.wait_for("certificates activated");
    let second = site.certificate().unwrap();
    assert_ne!(first, second);

    drop(pebble);
    site.server.wait_for("certificate failed");
    assert!(site.certificate() == Some(second));
}

#[test]
fn advice_of_the_authority_is_followed() {
    let authority = free_port();
    let mut site = Site::start(authority);
    site.server.wait_for("certificate failed");
    let directory = site.server.directory.clone();
    let pebble = Pebble::start(&directory, authority, site.http, 90 * DAY);
    site.server.signal("HUP");
    site.server.wait_for("certificates activated");

    // Without advice, this certificate would be renewed after 60 days.
    let first = stored_certificate(&directory.join("storage"));
    pebble.advise_renewal(&first);
    site.server.signal("HUP");
    site.server.wait_for("certificates activated");
    assert_ne!(stored_certificate(&directory.join("storage")), first);
}
