//! Other programs ask the running process over its socket.

use std::{
    fs,
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        net::UnixListener,
    },
    process::{Command, Output},
};

use serde_json::Value;

use crate::{
    common::{Running, free_port},
    config, request,
};

fn start(name: &str) -> (Running, u16) {
    let (front, back) = (free_port(), free_port());
    let server = Running::start(name, |directory| config(directory, front, back));
    (server, front)
}

fn command(server: &Running, name: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_3lisx"))
        .arg(name)
        .env("RUNTIME_DIRECTORY", &server.directory)
        .output()
        .unwrap()
}

/// Status and answer of a request with a configuration.
fn ask(server: &Running, method: &str, path: &str, text: &str, headers: &[&str]) -> (u16, Value) {
    let body = server.directory.join("body");
    fs::write(&body, text).unwrap();
    let output = Command::new("curl")
        .args([
            "--silent",
            "--request",
            method,
            "--write-out",
            "%{http_code}",
        ])
        .arg("--unix-socket")
        .arg(server.directory.join("control.sock"))
        .arg("--data-binary")
        .arg(format!("@{}", body.display()))
        .args(headers.iter().flat_map(|header| ["--header", header]))
        .arg(format!("http://3lisx{path}"))
        .output()
        .unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    let (answer, status) = output.rsplit_once('\n').unwrap();
    (
        status.parse().unwrap(),
        serde_json::from_str(answer).unwrap(),
    )
}

fn active_version(server: &Running) -> String {
    let (status, answer) = ask(server, "GET", "/status", "", &[]);
    assert_eq!(status, 200);
    answer["configuration"].as_str().unwrap().into()
}

#[test]
fn commands_show_the_result() {
    let (server, front) = start("commands");
    let version = active_version(&server);
    let status = command(&server, "status");
    assert!(status.status.success());
    let status = String::from_utf8(status.stdout).unwrap();
    assert!(status.contains(&version[..12]), "{status}");

    server.change_config("example.com", "example.org");
    assert!(command(&server, "reload").status.success());
    let response = request(&server, front);
    assert_eq!(response, "307 https://example.org/secret?token=geheim");
    assert_ne!(active_version(&server), version);

    server.change_config("listeners = [\"front\"]", "listeners = [\"missing\"]");
    let failed = command(&server, "reload");
    assert_eq!(failed.status.code(), Some(1));
    let message = String::from_utf8(failed.stderr).unwrap();
    assert!(message.contains("missing"), "{message}");
    assert_eq!(request(&server, front), response);
}

#[test]
fn only_the_next_version_is_activated() {
    let (server, front) = start("activation");
    let file = server.directory.join("config.toml");
    let original = fs::read_to_string(&file).unwrap();
    let changed = original.replace("example.com", "example.org");
    let base = active_version(&server);
    let based_on = format!("If-Match: \"{base}\"");
    let activate = |text: &str, headers: &[&str]| ask(&server, "PUT", "/config", text, headers);

    let (status, answer) = ask(&server, "POST", "/check", &changed, &[]);
    assert_eq!((status, &answer["valid"]), (200, &Value::Bool(true)));
    let (status, answer) = ask(&server, "POST", "/check", "version = 1\nnonsense = 1", &[]);
    assert_eq!((status, &answer["valid"]), (200, &Value::Bool(false)));
    assert_eq!(answer["problems"][0]["severity"], "error");
    assert_eq!(activate(&changed, &[]).0, 428);
    assert_eq!(activate("nonsense", &[&based_on]).0, 422);
    assert_eq!(active_version(&server), base);

    assert_eq!(activate(&changed, &[&based_on]).0, 200);
    assert_eq!(activate(&original, &[&based_on]).0, 412);
    let response = request(&server, front);
    assert_eq!(response, "307 https://example.org/secret?token=geheim");
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
}

#[test]
fn requests_that_make_no_sense_are_refused() {
    let (server, _) = start("refused");
    let large = " ".repeat(1024 * 1024 + 1);
    assert_eq!(ask(&server, "POST", "/check", &large, &[]).0, 413);
    assert_eq!(ask(&server, "GET", "/reload", "", &[]).0, 404);
    let socket = server.directory.join("control.sock");
    let mode = fs::metadata(socket).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

/// Whoever can write to the directory could put another socket in place of the real one.
#[test]
fn directory_of_others_is_not_used() {
    let (front, back) = (free_port(), free_port());
    let mut other = None;
    let server = Running::start("exposed", |directory| {
        let everybody = fs::Permissions::from_mode(0o777);
        fs::set_permissions(directory, everybody).unwrap();
        let config = config(directory, front, back);
        other = Some(directory.join("control.sock"));
        config
    });
    let socket = other.unwrap();
    assert!(!socket.exists());
    assert!(
        request(&server, front).starts_with("307"),
        "still serves sites"
    );

    drop(UnixListener::bind(&socket).unwrap());
    let status = command(&server, "status");
    assert_eq!(status.status.code(), Some(2));
    let message = String::from_utf8(status.stderr).unwrap();
    assert!(message.contains("other users can replace it"), "{message}");
}

#[test]
fn socket_of_an_ended_process_is_replaced() {
    let (front, back) = (free_port(), free_port());
    let server = Running::start("stale", |directory| {
        drop(UnixListener::bind(directory.join("control.sock")).unwrap());
        config(directory, front, back)
    });
    active_version(&server);
}

#[test]
fn socket_of_another_process_stays() {
    let (front, back) = (free_port(), free_port());
    let mut other = None;
    let server = Running::start("occupied", |directory| {
        let socket = directory.join("control.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        other = Some((listener, fs::metadata(socket).unwrap().ino()));
        config(directory, front, back)
    });
    let socket = fs::metadata(server.directory.join("control.sock")).unwrap();
    assert_eq!(other.unwrap().1, socket.ino());
    assert_eq!(
        request(&server, front),
        "307 https://example.com/secret?token=geheim"
    );
}
