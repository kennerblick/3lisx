use super::{hosts::check_host, listeners::overlaps, servers::check_server, validate};
use crate::{Problem, Severity};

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

    let site = "[[site]]";
    error(site, "[[site]]\nmax_body_mib = 0", "at least 1");
    error(site, "[[site]]\nname = \"a b\"", "invalid name");
    error(site, "[[site]]\nname = \"..\"", "invalid name");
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
    error("path = \"/health\"", "path = \"health\"", "invalid path");
    error("path = \"/health\"", "path = \"/a#b\"", "invalid path");
    error("path = \"/health\"", "path = \"/a b\"", "invalid path");
    error("status = 200", "status = 101", "between 200 and 599");
    error("_seconds = 10", "_seconds = 0", "between 1 and 3600");
    error("chain = \"/", "chain = \"", "not an absolute path");
    error(redirect, "/relative", "absolute http(s) URL");
    error(redirect, "https://{uri}", "absolute http(s) URL");
    error(redirect, "https://a/{path}", "absolute http(s) URL");
    error(redirect, "javascript:alert(1)", "absolute http(s) URL");
    error(redirect, "https://a/\\r\\nX: y", "absolute http(s) URL");
    error(redirect, "https://a/ü", "absolute http(s) URL");
}

#[test]
fn names_of_sites_are_optional_and_unique() {
    let named = |first: &str, second: &str| {
        let text = VALID.replacen("[[site]]", &format!("[[site]]\nname = {first:?}"), 1);
        let (start, end) = text.rsplit_once("[[site]]").unwrap();
        check(&format!("{start}[[site]]\nname = {second:?}{end}"))
    };
    assert_eq!(named("shop", "shop-http"), []);
    assert!(named("shop", "shop")[0].message.contains("duplicate name"));
}

#[test]
fn weak_choices_warn() {
    let warn = |from, to, message| expect(from, to, Severity::Warning, message);
    warn("\"modern\"", "\"compatibility\"", "TLS 1.2");
    warn("\"modern\"", "\"strict\"", "locks out all");
    warn("\"modern\"", "\"hybrid-p384\"", "nor P-384");
    warn("\"/var/www/example.com\"", "\"/\"", "whole file system");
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

/// The example with an automatic certificate. The wildcard cannot be used then.
fn automatic() -> String {
    VALID
        .replace(", \"*.example.com\"", "")
        .replace(
            "chain = \"/etc/3lisx/certs/example.com/chain.pem\"\n",
            "acme = true\n",
        )
        .replace("key = \"/etc/3lisx/certs/example.com/key.pem\"\n", "")
        + "[acme]\ndirectory = \"https://ca.example/directory\"\nterms_of_service_agreed = true\n"
}

#[test]
fn automatic_certificates() {
    assert_eq!(check(&automatic()), []);
    for (from, to, message) in [
        ("agreed = true", "agreed = false", "agree to them"),
        ("https://ca", "http://ca", "https:// URL"),
        ("https://ca", "https://..", "https:// URL"),
        ("[acme]", "[acme]\nstorage = \"acme\"", "absolute path"),
        ("acme = true", "acme = true\nkey = \"/key\"", "needs either"),
        ("acme = true", "", "needs either"),
        ("\"example.com\"", "\"*.example.com\"", "wildcards"),
        (":80\"", ":8080\"", "port 80"),
        ("0.0.0.0:80\"", "127.0.0.1:80\"", "port 80 of a public"),
        ("0.0.0.0:80\"", "[::1]:80\"", "port 80 of a public"),
    ] {
        let text = automatic();
        assert!(text.contains(from), "{from}");
        let found = check(&text.replace(from, to));
        assert!(
            found.len() == 1 && found[0].message.contains(message),
            "{message}: {found:#?}"
        );
    }
    let without_section = automatic().replace("[acme]", "[unused]");
    assert!(crate::parse(&without_section).is_err());
    let without_section = automatic().split("[acme]").next().unwrap().to_owned();
    assert!(check(&without_section)[0].message.contains("[acme]"));
}

#[test]
fn health_address() {
    let check = |address| check(&format!("{VALID}\n[health]\naddress = {address:?}"));
    assert_eq!(check("127.0.0.1:9090"), []);
    assert_eq!(check("[::1]:9090"), []);
    for (address, severity) in [
        ("127.0.0.1:0", Severity::Error),
        ("127.0.0.1:443", Severity::Error),
        ("0.0.0.0:9090", Severity::Warning),
    ] {
        let found = check(address);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].severity, severity, "{address}");
    }
}

#[test]
fn admin_address() {
    let check = |address| {
        let health = "[health]\naddress = \"127.0.0.1:9090\"";
        check(&format!(
            "{VALID}\n{health}\n[admin]\naddress = {address:?}"
        ))
    };
    assert_eq!(check("127.0.0.1:9443"), []);
    for (address, severity) in [
        ("127.0.0.1:443", Severity::Error),
        ("127.0.0.1:9090", Severity::Error),
        ("0.0.0.0:9443", Severity::Warning),
    ] {
        let found = check(address);
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].severity, severity, "{address}");
    }
}

#[test]
fn limits_allow_something() {
    for name in [
        "connections_per_client",
        "handshakes_per_client",
        "requests",
        "requests_per_client",
    ] {
        let check = |limit| check(&format!("{VALID}\n[limits]\n{name} = {limit}"));
        assert_eq!(check(1), [], "{name}");
        assert_eq!(check(0)[0].at, format!("limits.{name}"));
    }
    let upstream =
        |entry: &str| check(&VALID.replacen("[[upstream]]", &format!("[[upstream]]\n{entry}"), 1));
    assert_eq!(upstream("max_requests = 1\nmax_waiting = 0"), []);
    assert_eq!(
        upstream("max_requests = 0")[0].at,
        "upstream[0].max_requests"
    );
}

#[test]
fn request_limit() {
    let check = |rate, burst| {
        let limit =
            format!("[[site]]\nlimit = {{ requests_per_second = {rate}, burst = {burst} }}");
        check(&VALID.replacen("[[site]]", &limit, 1))
    };
    assert_eq!(check(1, 1), []);
    let problems = check(0, 0);
    let places: Vec<_> = problems.iter().map(|p| p.at.as_str()).collect();
    assert_eq!(
        places,
        ["site[0].limit.requests_per_second", "site[0].limit.burst"]
    );
}

#[test]
fn headers_of_a_site() {
    let check = |headers: &str| {
        let headers = format!("[[site]]\nheaders = {{ {headers} }}");
        check(&VALID.replacen("[[site]]", &headers, 1))
    };
    assert_eq!(check(r#"X-Frame-Options = "DENY", Server = """#), []);
    for wrong in [
        r#""a b" = "x""#,
        r#"Content-Length = "1""#,
        r#"transfer-encoding = """#,
        r#"X-Test = "a\r\nb""#,
        r#"X-Test = "ä""#,
        r#"X-Test = " a""#,
        r#"Server = "a", server = "b""#,
    ] {
        assert_eq!(check(wrong).len(), 1, "{wrong}");
    }
}

#[test]
fn listener_overlap() {
    let hit = |a: &str, b: &str| overlaps(a.parse().unwrap(), b.parse().unwrap());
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
fn routes_with_another_login_need_another_name() {
    let problems = |first: &str, second: &str| {
        let text = format!(
            "version = 1\n[[site]]\nhosts = [\"a.example\"]\nlisteners = []\n\
             [[site.route]]\n{first}\nredirect = \"https://a.example/\"\n\
             [[site.route]]\n{second}\nredirect = \"https://a.example/\"\n"
        );
        let problems = validate(&crate::parse(&text).unwrap());
        let found = |p: &&Problem| p.message.contains("only differs in its spelling");
        problems.iter().filter(found).count()
    };
    let login = "login = \"auth\"";
    for (open, protected) in [
        ("path = \"/admin\"", "path = \"/Admin/\""),
        ("path = \"/admin./x\"", "path = \"/admin/x\""),
        ("path = \"/A\"\nexact = true", "path = \"/a\"\nexact = true"),
    ] {
        assert_eq!(
            problems(open, &format!("{protected}\n{login}")),
            1,
            "{open}"
        );
        assert_eq!(
            problems(&format!("{open}\n{login}"), protected),
            1,
            "{open}"
        );
        assert_eq!(problems(open, protected), 0, "{open}");
    }
    let exact = format!("path = \"/admin\"\nexact = true\n{login}");
    assert_eq!(problems("path = \"/admin\"", &exact), 0);
}

#[test]
fn logins() {
    const LOGIN: &str = r#"
[[login]]
name = "auth"
upstream = "app"
path = "/api/authz/auth-request?a=b"
timeout_seconds = 10
headers = ["Remote-User", "Remote-Groups"]
redirect = "https://auth.example.com/?rd={url}"
"#;
    const ROUTE: &str = "[[site.route]]\n";
    let in_site = VALID.replacen(
        "certificate = \"example\"",
        "certificate = \"example\"\nlogin = \"auth\"\ncache = true",
        1,
    ) + LOGIN;
    let other_name = in_site.replace("\"Remote-User\"", "\"X-Forwarded-User\"");
    assert_eq!(check(&other_name), []);
    let with_exception = in_site.replacen(ROUTE, "[[site.route]]\npublic = true\n", 1);
    let in_route =
        format!("{VALID}{LOGIN}").replacen(ROUTE, "[[site.route]]\nlogin = \"auth\"\n", 1);
    for text in [&in_site, &with_exception, &in_route] {
        assert_eq!(check(text), []);
        let unencrypted = check(&text.replace("protocol = \"https\"", "protocol = \"http\""));
        let is_found = |p: &Problem| p.message.contains("https listeners only");
        assert!(unencrypted.iter().any(is_found), "{unencrypted:#?}");
    }

    let only_problem = |text: &str, from: &str, to: &str, message: &str| {
        assert!(text.contains(from), "{from}");
        let found = check(&text.replacen(from, to, 1));
        let is_found = |p: &Problem| p.message.contains(message);
        assert!(
            found.len() == 1 && found.iter().all(is_found),
            "{to}: {found:#?}"
        );
    };
    for (from, to, message) in [
        ("login = \"auth\"", "login = \"other\"", "unknown login"),
        ("login = \"auth\"", "", "only possible if"),
        (
            "public = true",
            "public = true\nlogin = \"auth\"",
            "contradicts",
        ),
        (
            "\"app\"\npath = \"/api",
            "\"none\"\npath = \"/api",
            "unknown upstream",
        ),
        ("\"/api/authz", "\"api/authz", "invalid path"),
        (
            "seconds = 10\nheaders",
            "seconds = 0\nheaders",
            "between 1 and 30",
        ),
        (
            "seconds = 10\nheaders",
            "seconds = 31\nheaders",
            "between 1 and 30",
        ),
        ("\"Remote-User\"", "\"Remote User\"", "invalid header name"),
        ("\"Remote-User\"", "\"X_Forwarded_For\"", "set by 3lisx"),
        ("\"Remote-User\"", "\"Host\"", "set by 3lisx"),
        ("\"Remote-User\"", "\"X-Original-URL\"", "set by 3lisx"),
        ("\"Remote-User\"", "\"remote_groups\"", "duplicate header"),
        ("\"Remote-User\"", "\"remote.groups\"", "duplicate header"),
        (
            "\"Remote-User\"",
            "\"Authorization\"",
            "request of the client",
        ),
        (
            "\"Remote-User\"",
            "\"Content_Type\"",
            "request of the client",
        ),
        ("\"Remote-User\"", "\"Set-Cookie\"", "request of the client"),
        ("\"https://auth", "\"http://auth", "https URL"),
        ("\"https://auth.example.com/", "\"/login", "https URL"),
        ("{url}", "{uri}", "https URL"),
        ("{url}", "\\r\\nX: y", "https URL"),
    ] {
        only_problem(&with_exception, from, to, message);
    }
    only_problem(
        &in_route,
        "login = \"auth\"",
        "login = \"other\"",
        "unknown login",
    );
}

#[test]
fn forwarded_paths_contain_no_semicolon() {
    let found = check(&VALID.replacen("path = \"/\"", "path = \"/a;b\"", 1));
    assert!(
        found.len() == 1 && found[0].message.contains("not forwarded"),
        "{found:#?}"
    );
}

#[test]
fn logs_are_complete_and_stay_out_of_other_places() {
    let host = crate::parse(VALID).unwrap().sites[0].hosts[0].clone();
    let root = "[[site]]\nhosts = [\"*.files.example\"]\nlisteners = [\"http\"]\n\
                [[site.route]]\npath = \"/\"\nroot = \"/srv/www\"\n";
    let found = |logs: &str| {
        let found = check(&format!("{VALID}\n{root}\n{logs}"));
        let others = |p: &Problem| !p.message.contains("unencrypted HTTP");
        let found = found
            .into_iter()
            .filter(others)
            .map(|p| format!("{}: {}", p.at, p.message));
        found.collect::<Vec<_>>()
    };
    let all = format!(
        "[[log]]\n[[log]]\nformat = \"combined\"\nfile = \"/var/log/a.log\"\n\
         hosts = [{host:?}, \"*.files.example\", \"a.files.example\"]\n\
         [[log]]\nformat = \"errors\"\nfile = \"/var/log/b.log\""
    );
    assert_eq!(found(&all), [""; 0]);
    for (log, message) in [
        ("file = \"a.log\"", "absolute path"),
        ("file = \"/var/log/../a.log\"", "without \"..\""),
        ("file = \"/var/lib/3lisx/acme/key.pem\"", "end with .log"),
        ("file = \"/var/log/log\"", "end with .log"),
        ("file = \"/srv/www/a/b.log\"", "visitors could read it"),
        ("[[log]]", "same place"),
        ("hosts = [\"other.example\"]", "nothing would be logged"),
        ("hosts = [\"a.b.files.example\"]", "nothing would be logged"),
        ("format = \"errors\"", "requests are not logged"),
    ] {
        let found = found(&format!("[[log]]\n{log}"));
        assert!(
            found.len() == 1 && found[0].contains(message),
            "{log}: {found:?}"
        );
    }
}

/// What the check says about the routes of a site.
fn check_routes(routes: &str) -> Vec<(Severity, String, String)> {
    let text = format!(
        "version = 1\n[[listener]]\nname = \"http\"\naddress = \"127.0.0.1:80\"\n\
         protocol = \"http\"\n[[upstream]]\nname = \"app\"\nservers = [\"http://localhost:1\"]\n\
         [[site]]\nhosts = [\"a.example\"]\nlisteners = [\"http\"]\nroute = [{routes}]\n"
    );
    let found = check(&text).into_iter();
    let in_routes = found.filter(|problem| problem.at.contains("route"));
    in_routes.map(|p| (p.severity, p.at, p.message)).collect()
}

#[test]
fn kinds_of_routes_are_checked() {
    let both = r#"{ path = "/", ending = ".php", exact = true, upstream = "app" }"#;
    assert!(check_routes(both)[0].2.contains("contradict"));
    for ending in ["php", ".", "", ".PHP", ".tar.gz", "*.php", ".p/p"] {
        let route = format!("{{ path = \"/\", ending = {ending:?}, upstream = \"app\" }}");
        let found = check_routes(&route);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, Severity::Error);
        assert!(found[0].2.contains("invalid ending"), "{found:?}");
    }
}

#[test]
fn routes_may_share_a_path_if_their_kind_differs() {
    const MIXED: &str = r#"
        { path = "/", root = "/srv" },
        { path = "/", ending = ".php", upstream = "app" },
        { path = "/", ending = ".cgi", upstream = "app" },
        { path = "/", exact = true, upstream = "app" },
        { path = "/a.php", exact = true, upstream = "app" },
    "#;
    assert_eq!(check_routes(MIXED), []);
    for (second, title) in [
        (r#"path = "/", exact = true"#, "/ (exact)"),
        (r#"path = "/", ending = ".php""#, "/*.php"),
    ] {
        let found = check_routes(&format!("{MIXED}{{ {second}, upstream = \"app\" }}"));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].2.contains(&format!("{title:?}")), "{found:?}");
    }
}

#[test]
fn overlooked_results_of_routes_are_warnings() {
    let hidden = r#"
        { path = "/", root = "/srv" },
        { path = "/", ending = ".php", upstream = "app" },
        { path = "/docs/", root = "/srv" },
        { path = "/api", upstream = "app" },
        { path = "/real/", ending = ".php", upstream = "app" },
        { path = "/real/", root = "/srv" },
        { path = "/really/", root = "/srv" },
    "#;
    let found = check_routes(hidden);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].0, Severity::Warning);
    assert!(found[0].1.ends_with(".route[1].ending"), "{found:?}");
    assert!(
        found[0].2.contains("below /docs/, /api, /really/,"),
        "{found:?}"
    );

    for route in [r#"path = "/a.php""#, r#"path = "/", ending = ".php""#] {
        let found = check_routes(&format!("{{ {route}, root = \"/srv\" }}"));
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].0, Severity::Warning);
        assert!(found[0].2.contains("never delivers PHP"), "{found:?}");
    }
}

#[test]
fn source_code_of_single_scripts_is_protected() {
    let config = |script: &str, root: &str| {
        let text = format!(
            "version = 1\n{PHP}\
             [[site]]\nhosts = [\"a.example\"]\nlisteners = []\n\
             [[site.route]]\npath = \"{script}\"\nexact = true\nupstream = \"php\"\n\
             script_root = \"/srv/www\"\n\
             [[site]]\nhosts = [\"b.example\"]\nlisteners = []\n\
             [[site.route]]\npath = \"/\"\nroot = \"{root}\"\n"
        );
        crate::parse(&text).unwrap()
    };
    let warnings = |config: &crate::Config| {
        let problems = validate(config).into_iter();
        let problems = problems.filter(|p| p.at == "site[0].route[0]");
        problems.map(|p| p.message).collect::<Vec<_>>()
    };
    for root in ["/srv/www", "/srv/www/", "/srv", "/srv/www/app", "/"] {
        let config = config("/app/run.PY", root);
        assert_eq!(config.program_endings(&config.sites[1]), [".py"], "{root}");
        assert!(warnings(&config)[0].contains("any .py files"), "{root}");
    }
    for root in ["/srv/www2", "/var"] {
        let config = config("/app/run.py", root);
        assert!(config.program_endings(&config.sites[1]).is_empty());
        assert_eq!(config.program_endings(&config.sites[0]), [".py"]);
        assert!(warnings(&config).is_empty());
    }
    assert!(warnings(&config("/a.php", "/srv/www")).is_empty());
    assert!(warnings(&config("/run", "/srv/www"))[0].contains("no ending"));
}

const PHP: &str = "[[upstream]]\nname = \"php\"\nservers = [\"fastcgi:///run/php.sock\"]\n";

#[test]
fn addresses_of_fastcgi_servers() {
    let found = |servers: &str, more: &str| {
        let upstream = format!("[[upstream]]\nname = \"php\"\nservers = [{servers}]\n{more}");
        let found = check(&format!("{VALID}{upstream}")).into_iter();
        found.map(|problem| problem.message).collect::<Vec<_>>()
    };
    let long = format!("\"fastcgi:///{}\"", "x".repeat(107));
    for good in [
        "\"fastcgi://127.0.0.1:9000\"",
        "\"fastcgi://[::1]:9000\", \"fastcgi:///run/php/php8.4-fpm.sock\"",
    ] {
        assert_eq!(found(good, ""), [""; 0], "{good}");
    }
    for bad in [
        "\"fastcgi://\"",
        "\"fastcgi://localhost\"",
        "\"fastcgi://localhost:0\"",
        "\"fastcgi://localhost:9000/\"",
        "\"fastcgi://u:p@localhost:9000\"",
        "\"fastcgi:///run/\"",
        "\"fastcgi:///run/a b\"",
        "\"fastcgi:///run/a\", \"http://localhost:1\"",
        &long,
    ] {
        let found = found(bad, "");
        assert_eq!(found.len(), 1, "{bad}: {found:?}");
        assert!(!found[0].contains("u:p"), "{found:?}");
    }
    let check = "[upstream.check]\npath = \"/\"\n";
    let found = found("\"fastcgi:///run/a\"", check);
    assert!(found[0].contains("not possible"), "{found:?}");
}

#[test]
fn scripts_need_a_suitable_route() {
    let found = |routes: &str, login: &str| {
        let start = VALID.find("[[site]]").unwrap();
        let site = format!(
            "{PHP}[[upstream]]\nname = \"auth\"\nservers = [\"http://localhost:1\"]\n\
             [[login]]\nname = \"auth\"\nupstream = \"{login}\"\npath = \"/x\"\n\
             [[site]]\nhosts = [\"php.example\"]\nlisteners = [\"https\"]\n\
             certificate = \"example\"\nroute = [{routes}]\n"
        );
        let found = check(&format!("{}{site}{}", &VALID[..start], &VALID[start..]));
        found.into_iter().map(|p| p.message).collect::<Vec<_>>()
    };
    const PAGES: &str = r#"{ path = "/", root = "/w", index = ["index.html", "index.php"] },"#;
    const APP: &str =
        r#"{ path = "/app/", ending = ".php", upstream = "php", script_root = "/w" },"#;
    const ONE: &str =
        r#"{ path = "/a/index.php", exact = true, upstream = "php", script_root = "/w" },"#;
    for good in [
        format!("{PAGES}{APP}"),
        format!("{PAGES}{ONE}"),
        format!("{APP}{ONE}"),
    ] {
        assert_eq!(found(&good, "auth"), [""; 0], "{good}");
    }
    for (routes, message) in [
        (APP.replace(", script_root = \"/w\"", ""), "required"),
        (APP.replace("\"/w\"", "\"w\""), "absolute"),
        (APP.replace("\"/w\"", "\"/\""), "whole file system"),
        (APP.replace("\"php\"", "\"auth\""), "only possible with"),
        (APP.replace("ending = \".php\", ", ""), "\"exact\" or"),
        (ONE.replace("index.php", ""), "name a script"),
        (PAGES.into(), "no route"),
        (
            PAGES.replace("\"/\", root", "\"/b\", root") + APP,
            "no route",
        ),
        (
            format!("{PAGES}{}", ONE.replace("{ ", "{ login = \"auth\", ")),
            "same login",
        ),
        (PAGES.replace("index.php", "a/b"), "invalid name"),
        (PAGES.replace("index.php", ".x"), "invalid name"),
        (PAGES.replace("index.php", "index.html"), "duplicate name"),
        (
            PAGES.replace("\"index.html\", \"index.php\"", ""),
            "at least one",
        ),
        (
            ONE.replace("{ ", "{ index = [\"a\"], "),
            "only possible with",
        ),
    ] {
        let found = found(&routes, "auth");
        assert_eq!(found.len(), 1, "{routes}: {found:?}");
        assert!(found[0].contains(message), "{routes}: {found:?}");
    }
    assert!(found(APP, "php")[0].contains("speaks HTTP"));
}

#[test]
fn limit_of_a_route() {
    let limit = "[[site.route]]\nlimit = { requests_per_second = 0, burst = 1 }";
    let problems = check(&VALID.replacen("[[site.route]]", limit, 1));
    assert_eq!(problems.len(), 1, "{problems:?}");
    assert_eq!(problems[0].at, "site[0].route[0].limit.requests_per_second");
}

#[test]
fn route_replaces_the_rate_of_its_site() {
    let rate = |site: &str, route: &str| {
        let text = VALID
            .replacen("[[site]]", &format!("[[site]]\n{site}"), 1)
            .replacen("[[site.route]]", &format!("[[site.route]]\n{route}"), 1);
        let config = crate::parse(&text).unwrap();
        config.sites[0].min_client_rate_of(&config.sites[0].routes[0])
    };
    assert_eq!(rate("", ""), 500);
    assert_eq!(rate("min_client_rate = 9", ""), 9);
    assert_eq!(rate("min_client_rate = 9", "min_client_rate = 0"), 0);
}

/// People who may only look can ask for a check.
#[test]
fn many_endings_do_not_take_long() {
    let route = |i: usize| match i % 2 {
        0 => format!("{{ path = \"/{i}\", upstream = \"app\" }},"),
        _ => format!("{{ path = \"/\", ending = \".{i}\", upstream = \"app\" }},"),
    };
    let start = std::time::Instant::now();
    let found = check_routes(&(0..1000).map(route).collect::<String>());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].2.starts_with("too many to find"), "{found:?}");
    assert!(start.elapsed().as_secs() < 10, "{:?}", start.elapsed());
}

#[test]
fn idle_time_of_a_route_is_limited() {
    for (seconds, is_valid) in [
        (0, false),
        (74, false),
        (75, true),
        (86_400, true),
        (86_401, false),
    ] {
        let route = format!("{{ path = \"/\", upstream = \"app\", idle_seconds = {seconds} }}");
        let found = check_routes(&route);
        assert_eq!(found.is_empty(), is_valid, "{seconds}: {found:?}");
    }
    let messages = check_routes("{ path = \"/a\", root = \"/srv\", idle_seconds = 100 },");
    assert!(
        format!("{messages:?}").contains("only possible with"),
        "{messages:?}"
    );
}
