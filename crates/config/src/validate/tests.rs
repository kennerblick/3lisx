use super::*;

const VALID: &str = include_str!("../../../../examples/reverse-proxy.toml");

fn check(text: &str) -> Vec<Problem> {
    validate(&crate::parse(text).unwrap())
}

/// Replaces `from` in the valid example and expects exactly one problem.
#[track_caller]
fn expect(from: &str, to: &str, severity: Severity, message: &str) {
    assert!(VALID.contains(from), "example no longer contains {from:?}");
    let found = check(&VALID.replacen(from, to, 1));
    assert!(
        found.len() == 1 && found[0].severity == severity && found[0].message.contains(message),
        "expected one {severity:?} containing {message:?}, got {found:#?}"
    );
}

#[test]
fn example_is_clean() {
    assert_eq!(check(VALID), []);
}

#[test]
fn unknown_keys_are_rejected_with_position() {
    let text = VALID.replacen("protocol", "protocl", 1);
    let error = crate::parse(&text).unwrap_err();
    assert!(
        error.contains("protocl") && error.contains("line"),
        "{error}"
    );
}

#[test]
fn empty_configuration_is_an_error() {
    assert_eq!(check("version = 1").len(), 1);
}

#[test]
fn single_mistakes() {
    let error = |from, to, message| expect(from, to, Severity::Error, message);
    let certificate = "certificate = \"example\"";
    let upstream = "upstream = \"app\"";
    let address = "\"0.0.0.0:443\"";
    let redirect = "https://{host}{uri}";

    error("version = 1", "version = 2", "unsupported schema version");
    error(
        "protocol = \"http\"",
        "protocol = \"http\"\ntls_profile = \"strict\"",
        "only valid for",
    );
    error(certificate, "", "uses an https listener");
    error(certificate, "certificate = \"nope\"", "unknown certificate");
    error(upstream, "upstream = \"nope\"", "unknown upstream");
    error(upstream, "", "exactly one of");
    error(
        upstream,
        "upstream = \"app\"\nroot = \"/srv\"",
        "exactly one",
    );
    error("\"/static\"", "\"/\"", "duplicate path");
    error("\"/static\"", "\"/a/../b\"", "invalid path");
    error("\"/static\"", "\"/a%2fb\"", "invalid path");
    error(address, "\"127.0.0.1:80\"", "conflicts with");
    error(address, "\"0.0.0.0:0\"", "port 0");
    error("chain = \"/", "chain = \"", "not an absolute path");
    error(redirect, "/relative", "absolute http(s) URL");
    error(redirect, "https://{uri}", "absolute http(s) URL");
    error(redirect, "https://a/{path}", "absolute http(s) URL");
    error(redirect, "javascript:alert(1)", "absolute http(s) URL");
    error(redirect, "https://a/\\r\\nX: y", "absolute http(s) URL");
}

#[test]
fn weak_choices_warn() {
    let warn = |from, to, message| expect(from, to, Severity::Warning, message);
    warn("\"modern\"", "\"compatibility\"", "TLS 1.2");
    warn("\"modern\"", "\"strict\"", "locks out");
    warn(
        "redirect = \"https://{host}{uri}\"",
        "upstream = \"app\"",
        "unencrypted",
    );
}

#[test]
fn duplicate_host_ignores_case_but_not_listener() {
    // The example itself serves the same host on two listeners.
    let extra = "\n[[site]]\nhosts = [\"EXAMPLE.com\"]\nlisteners = [\"http\"]\n\
                 [[site.route]]\npath = \"/\"\nredirect = \"https://example.org/\"\n";
    let found = check(&format!("{VALID}{extra}"));
    assert_eq!(found.len(), 1, "{found:#?}");
    assert!(found[0].message.contains("already served"));
}

#[test]
fn listener_overlap() {
    let listener = |address: &str| Listener {
        name: "x".into(),
        address: address.parse().unwrap(),
        protocol: Protocol::Http,
        tls_profile: None,
    };
    let hit = |a, b| overlaps(&listener(a), &listener(b));
    assert!(hit("0.0.0.0:80", "10.0.0.1:80"));
    assert!(hit("[::]:80", "[::1]:80"));
    assert!(hit("[::ffff:10.0.0.1]:80", "10.0.0.1:80"));
    assert!(!hit("[::]:80", "0.0.0.0:80"));
    assert!(!hit("10.0.0.1:80", "10.0.0.2:80"));
    assert!(!hit("10.0.0.1:80", "10.0.0.1:81"));
}

#[test]
fn servers() {
    for ok in [
        "http://10.0.0.1:80",
        "https://app.internal:8443",
        "http://[::1]:3000",
    ] {
        assert_eq!(check_server(ok), Ok(()), "{ok}");
    }
    for bad in [
        "",
        "10.0.0.1:80",
        "http://host",
        "http://host:0",
        "http://host:99999",
        "http://host:80/",
        "http://host:80/path",
        "http://host:80?q",
        "http://:80",
        "ftp://host:21",
    ] {
        assert!(check_server(bad).is_err(), "{bad}");
    }
    let credentials = check_server("http://user:hunter2@host:80").unwrap_err();
    assert!(!credentials.contains("hunter2"));
}

#[test]
fn host_names() {
    for ok in [
        "example.com",
        "*.example.com",
        "localhost",
        "xn--bcher-kva.example",
    ] {
        assert_eq!(check_host(ok), Ok(()), "{ok}");
    }
    for bad in [
        "",
        "*",
        "*.",
        "a.*.com",
        "*.*.com",
        "bücher.example",
        "a..b",
        "example.com.",
        "-a.com",
        "a_b.com",
        "10.0.0.1",
        "::1",
        "a.com:443",
    ] {
        assert!(check_host(bad).is_err(), "{bad}");
    }
}

#[test]
fn missing_files_are_errors() {
    let found = check_files(&crate::parse(VALID).unwrap());
    assert_eq!(found.len(), 3, "{found:#?}");
}

#[cfg(unix)]
#[test]
fn world_readable_key_is_an_error() {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::temp_dir().join(format!("elisx-key-{}", std::process::id()));
    std::fs::write(&path, "").unwrap();
    let count = |mode| {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        let mut report = Report::default();
        check_file(&mut report, "key".into(), path.to_str().unwrap(), true);
        report.0.len()
    };
    let counts = [count(0o640), count(0o644)];
    std::fs::remove_file(&path).unwrap();
    assert_eq!(counts, [0, 1]);
}
