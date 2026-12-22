//! Attacks against the management that occupy it, fill its disk or hide from the audit log.

use std::{
    fs,
    io::Write,
    net::TcpStream,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use rusqlite::Connection;

use crate::admin::Management;

fn database(management: &Management) -> Connection {
    Connection::open(management.state.join("management.db")).unwrap()
}

#[test]
fn nothing_is_activated_without_the_audit_log() {
    let management = Management::start("limits-audit");
    let access = &management.access("administrator");
    let (base, original) = management.active(access);
    let changed = original.replace("example.com", "example.org");
    let put = || management.ask("PUT", "/config", &[access, &base], &changed);

    let database = database(&management);
    let rename = |from: &str, to: &str| {
        let change = format!("ALTER TABLE {from} RENAME TO {to}");
        database.execute_batch(&change).unwrap();
    };
    rename("audit", "hidden");
    let refused = put();
    assert_eq!(refused.status, 500);
    assert!(!refused.body.contains("audit"), "{}", refused.body);
    assert_eq!(management.active(access), (base.clone(), original.clone()));
    let file = management.directory().join("config.toml");
    assert_eq!(fs::read_to_string(&file).unwrap(), original);

    rename("hidden", "audit");
    assert_eq!(put().status, 200);
    assert_eq!(fs::read_to_string(&file).unwrap(), changed);
}

#[test]
fn refused_requests_do_not_fill_the_disk() {
    let management = Management::start("limits-flood");
    let reader = &management.access("read-only");
    for i in 0..120 {
        let path = format!("/sites/{i}");
        assert_eq!(management.ask("DELETE", &path, &[reader], "").status, 403);
    }
    let count = "SELECT count(*) FROM audit WHERE who = 'read-only'";
    let written: u32 = database(&management)
        .query_row(count, (), |row| row.get(0))
        .unwrap();
    assert_eq!(written, 100);
}

#[test]
fn one_address_cannot_use_up_all_connections() {
    let management = Management::start("limits-connections");
    let access = &management.access("read-only");
    let address = ("127.0.0.1", management.port);
    let silent: Vec<_> = (0..64)
        .map(|_| TcpStream::connect(address).unwrap())
        .collect();
    let start = Instant::now();
    let output = Command::new("curl")
        .args(["--silent", "--insecure", "--interface", "127.0.0.2"])
        .args(["--max-time", "5", "--write-out", "%{http_code}"])
        .args(["--output", "/dev/null", "--header", access])
        .arg(format!(
            "https://127.0.0.1:{}/api/v1/status",
            management.port
        ))
        .output()
        .unwrap();
    assert_eq!(output.stdout, b"200", "after {:?}", start.elapsed());
    drop(silent);
}

#[test]
fn half_a_request_is_not_waited_for() {
    let management = Management::start("limits-headers");
    let start = Instant::now();
    let mut client = Command::new("openssl")
        .args(["s_client", "-quiet", "-connect"])
        .arg(format!("127.0.0.1:{}", management.port))
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut input = client.stdin.take().unwrap();
    input.write_all(b"GET / HTTP/1.1\r\nHost: 127").unwrap();
    client.wait().unwrap();
    let duration = start.elapsed();
    assert!(duration > Duration::from_secs(9), "{duration:?}");
    assert!(duration < Duration::from_secs(30), "{duration:?}");
}

#[test]
fn operators_cannot_keep_the_server_busy() {
    let management = Management::start("limits-cooldown");
    let operator = &management.access("operator");
    let administrator = &management.access("administrator");
    let ask = |path: &str, access: &str| management.ask("POST", path, &[access], "");
    let (base, text) = management.active(administrator);
    let listeners = "listeners = [\"back\"]";
    let named = text.replace(listeners, &format!("name = \"shop\"\n{listeners}"));
    let activated = management.ask("PUT", "/config", &[administrator, &base], &named);
    assert_eq!(activated.status, 200, "{}", activated.body);
    for path in ["/cache/clear", "/sites/shop/scan"] {
        assert_eq!(ask(path, operator).status, 200, "{path}");
        let refused = ask(path, operator);
        assert_eq!(refused.status, 429, "{path}: {}", refused.body);
        assert!(refused.headers.contains("retry-after: "), "{path}");
        assert_eq!(ask(path, administrator).status, 200, "{path}");
    }
}
