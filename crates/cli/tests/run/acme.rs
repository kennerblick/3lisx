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

const LIFETIME_SECONDS: u32 = 24;

struct Pebble(Child);

impl Pebble {
    /// Uses the certificate that 3lisx trusts.
    fn start(directory: &Path, port: u16, challenge_port: u16) -> Self {
        let (chain, key) = (
            directory.join("localhost"),
            directory.join("localhost.private"),
        );
        let config = serde_json::json!({ "pebble": {
            "listenAddress": format!("127.0.0.1:{port}"),
            "managementListenAddress": format!("127.0.0.1:{}", free_port()),
            "certificate": chain,
            "privateKey": key,
            "httpPort": challenge_port,
            "tlsPort": challenge_port,
            "retryAfter": { "authz": 1, "order": 1 },
            "keyAlgorithm": "ecdsa",
            "profiles": {
                "default": { "description": "", "validityPeriod": LIFETIME_SECONDS }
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
        sleep(Duration::from_secs(1));
        Self(process.unwrap())
    }
}

impl Drop for Pebble {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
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
    let pebble = Pebble::start(&directory, authority, site.http);

    // A reload does not wait for the next attempt.
    site.server.signal("HUP");
    site.server.wait_for("certificates activated");
    let first = site.certificate().unwrap();
    assert!(first.contains("Pebble"), "{first}");
    assert_private(&directory.join("storage"));

    site.server.wait_for("certificates activated");
    let second = site.certificate().unwrap();
    assert_ne!(first, second);

    drop(pebble);
    site.server.wait_for("certificate failed");
    assert_eq!(site.certificate(), Some(second));
}
