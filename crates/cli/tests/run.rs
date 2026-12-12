//! Starts the real executable, sends it through an HTTPS backend and stops it.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::{self, BufRead, BufReader, Lines},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
};

use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P384_SHA384};
use serde_json::Value;

/// A running 3lisx with its own directory for configuration and certificate.
struct Running {
    process: Child,
    log: Lines<BufReader<ChildStdout>>,
    directory: PathBuf,
    port: u16,
}

impl Running {
    fn start(name: &str) -> Self {
        let (front, back) = (free_port(), free_port());
        let directory = std::env::temp_dir().join(format!("elisx-{name}-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        write_config(&directory, front, back);
        let mut process = Command::new(env!("CARGO_BIN_EXE_3lisx"))
            .arg("run")
            .arg(directory.join("config.toml"))
            .env("SSL_CERT_FILE", directory.join("chain"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let log = BufReader::new(process.stdout.take().unwrap()).lines();
        let mut server = Self {
            process,
            log,
            directory,
            port: front,
        };
        server.wait_for("listening");
        server.wait_for("listening");
        server
    }

    fn wait_for(&mut self, event: &str) {
        let found = self
            .log
            .by_ref()
            .map(parse)
            .any(|entry| entry["event"] == event);
        assert!(found, "{event}");
    }

    fn signal(&self, name: &str) {
        let process = self.process.id().to_string();
        let status = Command::new("kill").args(["-s", name, &process]).status();
        assert!(status.unwrap().success());
    }

    /// Status and redirect target.
    fn request(&self) -> String {
        let output = Command::new("curl")
            .args(["--silent", "--write-out", "%{http_code} %{redirect_url}"])
            .arg("--cacert")
            .arg(self.directory.join("chain"))
            .arg(format!("https://localhost:{}/secret?token=1", self.port))
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn change_config(&self, from: &str, to: &str) {
        let path = self.directory.join("config.toml");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from));
        fs::write(path, text.replace(from, to)).unwrap();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn parse(line: io::Result<String>) -> Value {
    serde_json::from_str(&line.unwrap()).unwrap()
}

fn free_port() -> u16 {
    let socket = TcpListener::bind("127.0.0.1:0").unwrap();
    socket.local_addr().unwrap().port()
}

/// The first listener forwards to the second one, which redirects.
fn write_config(directory: &Path, front: u16, back: u16) {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
    let certificate = CertificateParams::new(vec!["localhost".into()])
        .unwrap()
        .self_signed(&key)
        .unwrap();
    let (chain_file, key_file) = (directory.join("chain"), directory.join("private"));
    fs::write(&chain_file, certificate.pem()).unwrap();
    fs::write(&key_file, key.serialize_pem()).unwrap();
    Command::new("chmod")
        .arg("600")
        .arg(&key_file)
        .status()
        .unwrap();
    let config = format!(
        r#"
        version = 1
        [[certificate]]
        name = "localhost"
        chain = {chain_file:?}
        key = {key_file:?}
        [[upstream]]
        name = "back"
        servers = ["https://localhost:{back}"]
        [[listener]]
        name = "front"
        address = "127.0.0.1:{front}"
        protocol = "https"
        [[listener]]
        name = "back"
        address = "127.0.0.1:{back}"
        protocol = "https"
        [[site]]
        hosts = ["localhost"]
        listeners = ["front"]
        certificate = "localhost"
        [[site.route]]
        path = "/"
        upstream = "back"
        [[site]]
        hosts = ["localhost"]
        listeners = ["back"]
        certificate = "localhost"
        [[site.route]]
        path = "/"
        redirect = "https://example.com{{uri}}"
        "#
    );
    fs::write(directory.join("config.toml"), config).unwrap();
}

#[test]
fn serves_logs_and_stops() {
    let mut server = Running::start("run");
    let response = server.request();
    server.signal("TERM");
    let log: Vec<Value> = server.log.by_ref().map(parse).collect();

    assert_eq!(
        response, "307 https://example.com/secret?token=1",
        "{log:#?}"
    );
    assert!(server.process.wait().unwrap().success());
    let request = log.iter().find(|entry| entry["listener"] == "front");
    let request = request.unwrap();
    assert_eq!(request["status"], 307);
    assert_eq!(request["upstream"], "back");
    assert_eq!(request["complete"], true);
    assert_eq!(request["path"], "/secret");
    assert!(!log.iter().any(|entry| entry.to_string().contains("token")));
    assert_eq!(log.last().unwrap()["event"], "stopped");
}

#[test]
fn hangup_reloads_only_valid_configurations() {
    let mut server = Running::start("reload");

    server.change_config("example.com", "example.org");
    server.signal("HUP");
    server.wait_for("reloaded");
    assert_eq!(server.request(), "307 https://example.org/secret?token=1");

    server.change_config("example.org", "example.net");
    server.change_config("version = 1", "version = 2");
    server.signal("HUP");
    server.wait_for("reload failed, nothing changed");
    assert_eq!(server.request(), "307 https://example.org/secret?token=1");
}
