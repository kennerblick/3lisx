//! Every activated configuration is kept and can be activated again.

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Output},
};

use crate::{
    common::{Running, free_port},
    config, request,
};

fn history(server: &Running, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_3lisx"))
        .arg("history")
        .args(args)
        .env("STATE_DIRECTORY", &server.directory)
        .output()
        .unwrap()
}

/// The short names of the versions, oldest first.
fn versions(server: &Running) -> Vec<String> {
    let list = String::from_utf8(history(server, &[]).stdout).unwrap();
    let version = |line: &str| line.split_whitespace().nth(1).unwrap().to_owned();
    list.lines().map(version).collect()
}

fn reload(server: &mut Running) {
    server.signal("HUP");
    server.wait_for("reloaded");
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn older_version_is_activated_again() {
    let (front, back) = (free_port(), free_port());
    let mut server = Running::start("history", |directory| config(directory, front, back));
    let file = server.directory.join("config.toml");
    let original = fs::read_to_string(&file).unwrap();

    server.change_config("example.com", "example.org");
    reload(&mut server);
    reload(&mut server);
    let [first, second] = &versions(&server)[..] else {
        unreachable!("a reload without a change is not a new activation");
    };

    let kept = history(&server, &[first]).stdout;
    assert_eq!(String::from_utf8(kept).unwrap(), original);
    fs::write(&file, &original).unwrap();
    reload(&mut server);
    let response = request(&server, front);
    assert_eq!(response, "307 https://example.com/secret?token=geheim");
    assert_eq!(
        versions(&server),
        [first.clone(), second.clone(), first.clone()]
    );
}

#[test]
fn rollback_activates_and_writes_an_older_version() {
    let (front, back) = (free_port(), free_port());
    let mut server = Running::start("rollback", |directory| config(directory, front, back));
    let file = server.directory.join("config.toml");
    let original = fs::read_to_string(&file).unwrap();
    server.change_config("example.com", "example.org");
    let changed = fs::read_to_string(&file).unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_3lisx"))
            .args(args)
            .env("RUNTIME_DIRECTORY", &server.directory)
            .output()
            .unwrap()
    };
    let rollback = |version: &str, comment: &str| {
        let output = run(&["rollback", file.to_str().unwrap(), version, comment]);
        output.status.code().unwrap()
    };
    let active = || String::from_utf8(run(&["config"]).stdout).unwrap();
    // It answers once the history is written.
    assert_eq!(active(), original);
    let first = versions(&server).remove(0);

    assert_eq!(rollback(&first, ""), 1, "an edit would be lost");
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);

    assert!(run(&["reload"]).status.success());
    for (version, comment) in [("0000", ""), ("../config", ""), (&first, "two\nlines")] {
        assert_eq!(rollback(version, comment), 1, "{version} {comment}");
    }
    let other = fs::File::open(&server.directory).unwrap();
    other.lock().unwrap();
    assert_eq!(rollback(&first, ""), 1, "another program is changing it");
    // Closing the file is not enough while another test starts a program, which inherits it.
    other.unlock().unwrap();
    assert_eq!(active(), changed);

    assert_eq!(rollback(&first, "too slow"), 0);
    assert_eq!(active(), original);
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    let list = String::from_utf8(history(&server, &[]).stdout).unwrap();
    assert!(list.ends_with("  command-line  too slow\n"), "{list}");

    server.process.kill().unwrap();
    server.process.wait().unwrap();
    let run = |args: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_3lisx"));
        let command = command
            .args(args)
            .env("RUNTIME_DIRECTORY", &server.directory);
        command.output().unwrap().status.code()
    };
    assert_eq!(run(&["config"]), Some(2));
    assert_eq!(run(&["rollback", file.to_str().unwrap(), &first]), Some(2));
}

#[test]
fn kept_versions_are_protected() {
    let (front, back) = (free_port(), free_port());
    let mut server = Running::start("protected", |directory| config(directory, front, back));
    reload(&mut server);
    let directory = server.directory.join("versions");
    assert_eq!(mode(&directory), 0o700);
    assert_eq!(mode(&directory.join("activations")), 0o600);

    let mut files = fs::read_dir(&directory).unwrap().map(|e| e.unwrap().path());
    let file = files.find(|f| f.extension().is_some()).unwrap();
    assert_eq!(mode(&file), 0o400);
    fs::remove_file(&file).unwrap();
    fs::write(&file, "version = 1").unwrap();
    let version = &versions(&server)[0];
    let changed = history(&server, &[version]);
    assert_eq!(changed.status.code(), Some(2));
    assert!(changed.stdout.is_empty());

    for unknown in ["../config", "0000000000000"] {
        assert_eq!(history(&server, &[unknown]).status.code(), Some(2));
    }
}

#[test]
fn server_runs_without_a_place_for_the_history() {
    let (front, back) = (free_port(), free_port());
    let mut server = Running::start("no-history", |directory| {
        fs::write(directory.join("versions"), "not a directory").unwrap();
        config(directory, front, back)
    });
    server.wait_for("configuration not kept");
    let response = request(&server, front);
    assert_eq!(response, "307 https://example.com/secret?token=geheim");
}
