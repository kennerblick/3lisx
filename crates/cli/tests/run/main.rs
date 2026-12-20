//! Starts the real executable, sends it through an HTTPS backend and stops it.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod acme;
mod admin;
mod common;
mod control;
mod history;
mod login;
mod management_limits;
mod openapi;
mod roles;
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

/// For the second listener, which would refuse the port of the first one (ADR-0051).
const WITHOUT_PORT: [&str; 2] = ["--header", "Host: localhost"];

/// Status and redirect target.
fn request(server: &Running, port: u16) -> String {
    let output = Command::new("curl")
        .args(["--silent", "--write-out", "%{http_code} %{redirect_url}"])
        .args(WITHOUT_PORT)
        .arg("--cacert")
        .arg(server.directory.join("localhost"))
        .arg(format!("https://localhost:{port}/secret?token=geheim"))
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
    let log: Vec<Value> = server.log.iter().map(|line| parse(&line)).collect();

    assert_eq!(
        response, "307 https://example.com/secret?token=geheim",
        "{log:#?}"
    );
    assert!(server.process.wait().unwrap().success());
    let request = log.iter().find(|entry| entry["listener"] == "front");
    let request = request.unwrap();
    assert_eq!(request["status"], 307);
    assert_eq!(request["upstream"], "back");
    assert_eq!(request["complete"], true);
    assert_eq!(request["path"], "/secret");
    assert_eq!(request["query"], "token=***");
    assert!(!log.iter().any(|entry| entry.to_string().contains("geheim")));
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
        "307 https://example.org/secret?token=geheim"
    );

    server.change_config("example.org", "example.net");
    server.change_config("version = 1", "version = 2");
    server.signal("HUP");
    server.wait_for("reload failed, nothing changed");
    assert_eq!(
        request(&server, front),
        "307 https://example.org/secret?token=geheim"
    );
}

#[test]
fn log_files_are_opened_again_without_a_reload() {
    let (front, back) = (free_port(), free_port());
    let mut server = Running::start("logrotate", |directory| {
        let file = directory.join("access.log");
        let log = format!("[[log]]\nformat = \"combined\"\nfile = {file:?}\n");
        config(directory, front, back) + &log
    });
    let (file, old) = (
        server.directory.join("access.log"),
        server.directory.join("access.log.1"),
    );
    std::fs::rename(&file, old).unwrap();
    server.change_config("example.com", "example.org");
    server.signal("USR1");
    for _ in 0..500 {
        if file.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // A program that rotates logs must not activate what somebody is still writing.
    let target = "307 https://example.com/secret?token=geheim";
    assert_eq!(request(&server, front), target);
    server.signal("TERM");
    assert!(server.process.wait().unwrap().success());
    let log = std::fs::read_to_string(&file).unwrap();
    assert_eq!(log.lines().count(), 2, "{log}");
}

/// The pipe is full after a few lines. Before, the next request waited forever.
#[test]
fn output_that_nobody_reads_does_not_stop_the_server() {
    let (front, back) = (free_port(), free_port());
    let server = Running::start("unread", |directory| config(directory, front, back));
    let filler = "x".repeat(2000);
    let output = Command::new("curl")
        .args(["--silent", "--fail-early", "--max-time", "20"])
        .args(["--output", "/dev/null"])
        .args(WITHOUT_PORT)
        .args(["--write-out", "%{http_code} ", "--cacert"])
        .arg(server.directory.join("localhost"))
        .arg(format!("https://localhost:{front}/{filler}?[1-200]"))
        .output()
        .unwrap();
    let statuses = String::from_utf8_lossy(&output.stdout).into_owned();
    assert_eq!(statuses, "307 ".repeat(200));
}
