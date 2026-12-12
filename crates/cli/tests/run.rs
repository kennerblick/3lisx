//! Starts the real executable, sends it through an HTTPS backend and stops it.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    io::{BufRead, BufReader},
    net::TcpListener,
    path::Path,
    process::{Child, Command, Stdio},
};

use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P384_SHA384};
use serde_json::Value;

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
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
    let (front, back) = (free_port(), free_port());
    let directory = std::env::temp_dir().join(format!("elisx-run-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    write_config(&directory, front, back);

    let mut server = Running(
        Command::new(env!("CARGO_BIN_EXE_3lisx"))
            .arg("run")
            .arg(directory.join("config.toml"))
            .env("SSL_CERT_FILE", directory.join("chain"))
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let mut log = BufReader::new(server.0.stdout.take().unwrap())
        .lines()
        .map(|line| serde_json::from_str::<Value>(&line.unwrap()).unwrap());
    for _ in 0..2 {
        assert_eq!(log.next().unwrap()["event"], "listening");
    }

    let response = Command::new("curl")
        .args(["--silent", "--write-out", "%{http_code} %{redirect_url}"])
        .arg("--cacert")
        .arg(directory.join("chain"))
        .arg(format!("https://localhost:{front}/secret?token=1"))
        .output()
        .unwrap();
    let process = server.0.id().to_string();
    Command::new("kill").arg(&process).status().unwrap();
    let status = server.0.wait().unwrap();
    let log: Vec<Value> = log.collect();
    fs::remove_dir_all(&directory).unwrap();

    assert_eq!(
        String::from_utf8_lossy(&response.stdout),
        "307 https://example.com/secret?token=1",
        "{log:#?}"
    );
    assert!(status.success());
    let request = log
        .iter()
        .find(|entry| entry["listener"] == "front")
        .unwrap();
    assert_eq!(request["status"], 307);
    assert_eq!(request["upstream"], "back");
    assert_eq!(request["complete"], true);
    assert_eq!(request["path"], "/secret");
    assert!(!log.iter().any(|entry| entry.to_string().contains("token")));
    assert_eq!(log.last().unwrap()["event"], "stopped");
}
