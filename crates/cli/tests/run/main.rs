//! Starts the real executable, sends it through an HTTPS backend and stops it.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod acme;
mod admin;
mod common;
mod control;
mod history;
mod login;
mod openapi;
mod second_factor;

use std::{
    path::{Path, PathBuf},
    process::Command,
};

use common::{Running, create_certificate, free_port, parse};
use serde_json::Value;

fn program() -> PathBuf {
    env!("CARGO_BIN_EXE_3lisx").into()
}

/// The first listener forwards to the second one, which redirects.
fn config(directory: &Path, front: u16, back: u16) -> String {
    let (chain, key) = create_certificate(directory, "localhost");
    format!(
        r#"
        version = 1
        [[certificate]]
        name = "localhost"
        chain = {chain:?}
        key = {key:?}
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
    )
}

/// Status and redirect target.
fn request(server: &Running, port: u16) -> String {
    let output = Command::new("curl")
        .args(["--silent", "--write-out", "%{http_code} %{redirect_url}"])
        .arg("--cacert")
        .arg(server.directory.join("localhost"))
        .arg(format!("https://localhost:{port}/secret?token=1"))
        .output()
        .unwrap();
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn serves_logs_and_stops() {
    let (front, back) = (free_port(), free_port());
    let mut server = Running::start("run", |directory| config(directory, front, back));
    let response = request(&server, front);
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
    let (front, back) = (free_port(), free_port());
    let mut server = Running::start("reload", |directory| config(directory, front, back));

    server.change_config("example.com", "example.org");
    server.signal("HUP");
    server.wait_for("reloaded");
    assert_eq!(
        request(&server, front),
        "307 https://example.org/secret?token=1"
    );

    server.change_config("example.org", "example.net");
    server.change_config("version = 1", "version = 2");
    server.signal("HUP");
    server.wait_for("reload failed, nothing changed");
    assert_eq!(
        request(&server, front),
        "307 https://example.org/secret?token=1"
    );
}
