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
    let mut management = Management::start("limits-flood");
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

    let operator = &management.access("operator");
    assert_eq!(
        management.ask("DELETE", "/sites/x", &[operator], "").status,
        403
    );
    let lines = management.log.by_ref().map(|line| line.unwrap());
    let before: Vec<String> = lines
        .take_while(|line| !line.contains("operator: "))
        .collect();
    let logged = before
        .iter()
        .filter(|line| line.contains("read-only: DELETE"));
    assert_eq!(logged.count(), 100);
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

/// The client leaves while a backend keeps the check waiting.
#[test]
fn security_checks_are_in_the_audit_log_although_the_client_left() {
    let management = Management::start("limits-left");
    let administrator = &management.access("administrator");
    let silent = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = silent.local_addr().unwrap().port();
    std::thread::spawn(move || silent.incoming().map_while(Result::ok).collect::<Vec<_>>());
    let (base, text) = management.active(administrator);
    let backend = text
        .lines()
        .find(|line| line.contains("servers = "))
        .unwrap();
    let named = text
        .replace(
            backend,
            &format!("servers = [\"https://localhost:{port}\"]"),
        )
        .replace(
            "listeners = [\"front\"]",
            "name = \"slow\"\nlisteners = [\"front\"]",
        );
    let answer = management.ask("PUT", "/config", &[administrator, &base], &named);
    assert_eq!(answer.status, 200, "{}", answer.body);

    let operator = management.access("operator");
    let left = Command::new("curl")
        .args(["--silent", "--max-time", "1", "--request", "POST"])
        .arg("--cacert")
        .arg(management.state.join("certificate.pem"))
        .args(["--header", &operator])
        .arg(format!(
            "https://127.0.0.1:{}/api/v1/sites/slow/scan",
            management.port
        ))
        .status()
        .unwrap();
    assert_eq!(left.code(), Some(28), "curl gave up waiting");
    let is_written = (0..60).any(|_| {
        std::thread::sleep(Duration::from_millis(500));
        let log = management.ask("GET", "/audit", &[administrator], "").body;
        log.contains("POST /sites/slow/scan")
    });
    assert!(is_written, "the check is missing in the audit log");
}
