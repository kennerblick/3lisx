use elisx_config::{Config, Severity, parse, validate};

use super::{convert, import_text};
use crate::Import;
use crate::disk::Disk;

/// The import and its active part, which must be valid after agreeing to the terms.
fn check(import: Import) -> (Import, Config) {
    let text = import.text.replace("agreed = false", "agreed = true");
    let config = parse(&text).unwrap();
    assert_eq!(config.sites.len(), import.active_sites);
    if import.active_sites > 0 {
        let problems = validate(&config).into_iter();
        let errors: Vec<_> = problems.filter(|p| p.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "{errors:?}\n{}", import.text);
    }
    assert!(!import.text.contains("secret") && !notes(&import).contains("secret"));
    (import, config)
}

fn import(text: &str) -> (Import, Config) {
    check(import_text(text).unwrap())
}

fn notes(import: &Import) -> String {
    import
        .notes
        .iter()
        .map(|note| format!("{note}\n"))
        .collect()
}

/// The routes of a site without HTTPS, as `path target`. Empty if it is not active.
fn routes(site: &str) -> Vec<String> {
    let (import, config) = import(&format!("http://a.example {{\n{site}\n}}"));
    assert!(import.active_sites + import.inactive_sites <= 1);
    let routes = config.sites.iter().flat_map(|site| &site.routes);
    let describe = |route: &elisx_config::Route| {
        let targets = [&route.upstream, &route.root, &route.redirect];
        let target = targets.into_iter().flatten().next().unwrap();
        format!("{} {target}", route.path)
    };
    routes.map(describe).collect()
}

/// Every active site as `hosts listeners`.
fn sites(config: &Config) -> Vec<String> {
    let names = config.sites.iter();
    let names = names.map(|s| format!("{} {}", s.hosts.join("+"), s.listeners.join("+")));
    let mut names: Vec<String> = names.collect();
    names.sort();
    names
}

fn https_redirect(config: &Config) -> Option<&str> {
    let http = config
        .sites
        .iter()
        .find(|site| site.listeners == ["http"])?;
    http.routes[0].redirect.as_deref()
}

#[test]
fn a_site_gets_https_and_a_redirect() {
    let (import, config) = import("a.example, www.a.example\n\nreverse_proxy app:3000\n");
    assert_eq!(
        sites(&config),
        [
            "a.example+www.a.example http",
            "a.example+www.a.example https"
        ]
    );
    assert_eq!(https_redirect(&config), Some("https://{host}{uri}"));
    assert!(config.certificates[0].acme);
    assert!(import.text.contains("terms_of_service_agreed = false"));

    let (_, config) = self::import("a.example:8443 {\n reverse_proxy app:1\n}");
    assert_eq!(https_redirect(&config), Some("https://{host}:8443{uri}"));
}

#[test]
fn addresses_decide_about_https() {
    for (text, expected) in [
        ("http://a.example", &["a.example http"][..]),
        ("a.example:80", &["a.example http"]),
        ("http://a.example:8080", &["a.example http-8080"]),
        ("https://a.example", &["a.example http", "a.example https"]),
        ("a.example:443", &["a.example http", "a.example https"]),
        ("localhost", &["localhost http"]),
        ("a.internal", &["a.internal http"]),
        ("*.a.example", &["wildcard http"]),
        (":8080", &[]),
        ("http://192.0.2.1", &[]),
        ("a.example/path", &[]),
        ("{host}", &[]),
    ] {
        let (_, config) = import(&format!("{text} {{\n reverse_proxy app:1\n}}"));
        let expected: Vec<_> = expected
            .iter()
            .map(|s| s.replace("wildcard", "*.a.example"))
            .collect();
        assert_eq!(sites(&config), expected, "{text}");
    }
    let (_, config) =
        import("{\n auto_https disable_redirects\n}\na.example {\n reverse_proxy b:1\n}");
    assert_eq!(sites(&config), ["a.example https"]);
    let (_, config) =
        import("a.example {\n reverse_proxy b:1\n}\nhttp://a.example {\n reverse_proxy c:1\n}");
    assert!(
        config
            .sites
            .iter()
            .all(|site| site.routes[0].redirect.is_none())
    );
}

#[test]
fn directives_have_their_own_order() {
    assert_eq!(
        routes(
            "file_server
             root * /srv
             reverse_proxy /api/* api:1
             reverse_proxy /api/new/* new:1
             redir /old https://b.example{uri}
             root /img/* /pictures"
        ),
        [
            "/ /srv",
            "/api/ api-1",
            "/api/new/ new-1",
            "/img/ /pictures",
            "/old https://b.example{uri}",
        ]
    );
    // The proxy comes first in any case.
    assert_eq!(
        routes("root * /srv\nfile_server\nreverse_proxy app:1"),
        ["/ app-1"]
    );
    assert_eq!(
        routes("route {\n root * /srv\n file_server /a/*\n reverse_proxy app:1\n}"),
        ["/ app-1", "/a/ /srv"]
    );
}

#[test]
fn groups_exclude_each_other() {
    assert_eq!(
        routes(
            "handle {\n root * /srv\n try_files {path} /index.html\n file_server\n }
             handle /api/* {\n reverse_proxy api:1\n }
             handle_path /static/* {\n root * /data/static\n file_server\n }"
        ),
        ["/ /srv", "/api/ api-1", "/static/ /data"]
    );
    // What the group leaves must not reach the other proxy.
    let site = "handle /api/* {\n reverse_proxy /api/v1/* api:1\n }\nreverse_proxy app:1";
    assert!(routes(site).is_empty());
}

#[test]
fn what_is_protected_never_becomes_active() {
    for protection in [
        "basic_auth {\n me secret-hash\n }",
        "basicauth * {\n me secret-hash\n }",
        "forward_auth auth:1 {\n uri /check\n }",
        "some_plugin",
        "request_header X-User admin",
        "rewrite * /other{uri}",
        "respond 403",
        "uri strip_prefix /a",
        "templates",
    ] {
        let all = format!("{protection}\nreverse_proxy app:1");
        assert!(routes(&all).is_empty(), "{all}");
        for block in ["handle /admin/*", "route /admin/*", "handle_path /admin/*"] {
            let site = format!(
                "{block} {{\n {protection}\n reverse_proxy app:1\n }}\nreverse_proxy app:1"
            );
            assert!(routes(&site).is_empty(), "{site}");
        }
    }
    for protection in [
        "basic_auth /admin/* {\n me secret-hash\n }",
        "respond /admin/* 403",
        "@office {\n path /admin/*\n not remote_ip 192.0.2.0/24\n }\nrespond @office 403",
        "@no not remote_ip private_ranges\nabort @no",
        "@x path_regexp ^/x\nbasic_auth @x {\n me secret-hash\n }",
        "basic_auth @unknown {\n me secret-hash\n }",
    ] {
        let site = format!("{protection}\nreverse_proxy app:1");
        let text = format!("http://a.example {{\n{site}\n}}");
        let (import, config) = import(&text);
        assert!(config.sites.is_empty(), "{site}");
        assert_eq!(import.inactive_sites, 1, "{site}");
        assert!(import.text.contains("# - Caddyfile:"), "{}", import.text);
    }
}

#[test]
fn what_comes_first_is_not_protected() {
    let site = "basic_auth {\n me secret-hash\n }\nredir /old/* https://b.example";
    assert_eq!(routes(site), ["/old/ https://b.example"]);
}

#[test]
fn wildcard_sites_can_have_conditions_for_hosts() {
    let (import, config) = import(
        "*.a.example {
            tls {
                dns provider secret
            }
            @app host app.a.example
            handle @app {
                reverse_proxy app:1
            }
            @admin host admin.a.example
            handle @admin {
                basic_auth {
                    me secret-hash
                }
                reverse_proxy admin:1
            }
            handle {
                abort
            }
        }",
    );
    let https = sites(&config)
        .into_iter()
        .filter(|site| site.ends_with(" https"));
    assert_eq!(https.collect::<Vec<_>>(), ["app.a.example https"]);
    assert!(notes(&import).contains("nothing answers requests for \"admin.a.example\""));
}

#[test]
fn wildcards_do_not_replace_missing_hosts() {
    let (import, config) = import(
        "http://*.example {\n reverse_proxy app:1\n}
         http://admin.example {\n basic_auth {\n me secret\n }\n reverse_proxy b:1\n}",
    );
    assert!(config.sites.is_empty(), "{}", import.text);
    assert!(
        import
            .text
            .contains("requests for \"admin.example\" would reach it")
    );
}

#[test]
fn certificates_come_from_files_or_an_authority() {
    let site = |tls: &str| import(&format!("a.example {{\n{tls}\nreverse_proxy b:1\n}}"));
    let is_active = |config: &Config| sites(config).contains(&"a.example https".to_owned());
    let (_, config) = site("tls /a.pem /a.key");
    assert!(is_active(&config) && config.acme.is_none());
    assert_eq!(config.certificates[0].key.as_deref(), Some("/a.key"));
    let (_, config) = site("tls me@a.example {\n ca https://ca.example/dir\n protocols tls1.3\n}");
    assert_eq!(config.acme.unwrap().directory, "https://ca.example/dir");
    for tls in [
        "tls internal",
        "tls a.pem a.key",
        "tls {\n client_auth {\n mode require\n }\n }",
        "tls {\n eab id secret\n }",
        "tls {\n issuer internal\n }",
    ] {
        assert!(!is_active(&site(tls).1), "{tls}");
    }
    for option in [
        "local_certs",
        "auto_https off",
        "order respond first",
        "something_new",
    ] {
        let text = format!("{{\n{option}\n}}\na.example {{\n reverse_proxy b:1\n}}");
        assert!(!is_active(&import(&text).1), "{option}");
    }
}

#[test]
fn backends_need_fixed_addresses() {
    for (proxy, expected) in [
        ("app", Some("http://app:80")),
        ("https://app", Some("https://app:443")),
        (":9000", Some("http://localhost:9000")),
        ("b:1 a:1", Some("http://a:1 http://b:1")),
        ("{\n to app:1\n lb_policy first\n}", Some("http://app:1")),
        (
            "app:1 {\n transport http {\n tls\n }\n}",
            Some("https://app:1"),
        ),
        (
            "app:1 {\n header_up Host {host}\n header_up X-Real-IP {remote_host}\n}",
            Some("http://app:1"),
        ),
        ("", None),
        ("h2c://app:1", None),
        ("unix//run/app.sock", None),
        ("app:1-3", None),
        ("{$NAME:app}:1", Some("http://app:1")),
        ("{env.APP}:1", None),
        ("app:1 {\n header_up X-User admin\n}", None),
        ("app:1 {\n header_up -Cookie\n}", None),
        ("app:1 {\n rewrite /x\n}", None),
        ("app:1 {\n something_new\n}", None),
        ("app:1 {\n transport fastcgi\n}", None),
    ] {
        let (_, config) = import(&format!("http://a.example {{\nreverse_proxy {proxy}\n}}"));
        let servers = config
            .upstreams
            .first()
            .map(|upstream| upstream.servers.join(" "));
        assert_eq!(servers.as_deref(), expected, "{proxy}");
    }
    let (_, config) = import(
        "http://a.example\nreverse_proxy a:1 {\n health_uri /up\n health_interval 1m\n health_status 204\n}",
    );
    let check = config.upstreams[0].check.as_ref().unwrap();
    assert_eq!(
        (check.path.as_str(), check.status, check.interval_seconds),
        ("/up", 204, 60)
    );
}

#[test]
fn redirects_and_settings_are_translated() {
    for (redir, expected) in [
        (
            "https://{host}{uri} permanent",
            Some("/ https://{host}{uri}"),
        ),
        ("{scheme}://b.example{uri}", Some("/ http://b.example{uri}")),
        ("* /new 302", Some("/ http://{host}/new")),
        ("https://{labels.1}.example", None),
        ("https://b.example 401", None),
    ] {
        assert_eq!(
            routes(&format!("redir {redir}"))
                .first()
                .map(String::as_str),
            expected,
            "{redir}"
        );
    }
    let (import, config) = import(
        "http://a.example {
            header {
                X-Frame-Options DENY
                -Server
                +Link x
                Set-Cookie a
                X-Time {time.now}
            }
            header /x/* X-Path y
            request_body {
                max_size 10MB
            }
            encode gzip
            log
            reverse_proxy app:1
        }",
    );
    let site = &config.sites[0];
    assert_eq!(site.max_body_mib, Some(10));
    assert_eq!(site.headers["X-Frame-Options"], "DENY");
    assert_eq!(site.headers["Server"], "");
    assert_eq!(site.headers.len(), 2);
    for part in [
        "Caddyfile:6: Set-Cookie",
        "Caddyfile:9: header: only possible",
        "encode: only text files",
    ] {
        assert!(notes(&import).contains(part), "{part}\n{}", notes(&import));
    }
}

#[test]
fn files_need_a_fixed_directory() {
    for (site, expected) in [
        ("root /srv\nfile_server", Some("/ /srv")),
        ("file_server {\n root /srv\n hide .git\n}", Some("/ /srv")),
        ("root * /srv\nfile_server browse", Some("/ /srv")),
        ("file_server", None),
        ("root * www\nfile_server", None),
        ("root * /srv/{host}\nfile_server", None),
        ("root * /srv\nfile_server {\n hide passwords.txt\n}", None),
        ("root * /srv\nphp_fastcgi php:9000\nfile_server", None),
        (
            "root * /srv\ntry_files {path} {path}.html\nfile_server",
            None,
        ),
        ("handle_path /a/* {\n root * /srv\n file_server\n}", None),
    ] {
        assert_eq!(routes(site).first().map(String::as_str), expected, "{site}");
    }
}

#[test]
fn snippets_and_variables_are_inserted() {
    let text = "
(proxy) {
    reverse_proxy {args[0]} {
        {block}
    }
}
http://{$HOST:a.example} {
    import proxy app:1 {
        health_uri /up
    }
}
&(route) {
    reverse_proxy b:1
}
http://b.example {
    invoke route
}";
    let (import, config) = import(text);
    assert_eq!(sites(&config), ["a.example http", "b.example http"]);
    assert!(config.upstreams[0].check.is_some());
    assert!(notes(&import).contains("{$HOST}: this variable is not set here"));
    let variables = |name: &str| (name == "HOST").then(|| "c.example".to_owned());
    let (_, config) = check(convert("Caddyfile", text, &variables, Disk::Listed(&[])).unwrap());
    assert_eq!(sites(&config), ["b.example http", "c.example http"]);
}

#[test]
fn mistakes_name_their_line() {
    let endless = "(a) {\n import a\n}\na.example {\n import a\n}";
    let twice =
        "(a) {\n import b\n import b\n}\n(b) {\n import a\n import a\n}\na.example {\n import a\n}";
    let deep = "a {\n".repeat(100_000);
    for (text, expected) in [
        (
            "a.example {\n respond {$NAME}\n}",
            "Caddyfile:2: the variable NAME is not set",
        ),
        ("a.example {", "a block is not closed"),
        (
            "a.example {\n}\n}",
            "Caddyfile:3: this brace closes nothing",
        ),
        (
            "a.example { respond }",
            "Caddyfile:1: a brace must be at the end",
        ),
        (
            "a.example {\n import other\n}",
            "Caddyfile:2: other files are not read",
        ),
        ("a \"b", "Caddyfile:1: a text is not closed"),
        (endless, "too many imports"),
        (twice, "too many"),
        (&deep, "too many blocks"),
    ] {
        let message = import_text(text).unwrap_err();
        assert!(message.contains(expected), "{message}");
    }
    let many = "invoke a\n".repeat(10);
    let (import, _) = import(&format!(
        "&(a) {{\n{many}}}\nhttp://a.example {{\n invoke a\n}}"
    ));
    assert_eq!(import.active_sites, 0);
}

#[test]
fn forward_auth_only_lacks_the_login_page() {
    const LOGIN: &str = "forward_auth authelia:9091 {\n uri /api/authz/forward-auth
        copy_headers Remote-User Remote-Groups\n }\n";
    let site = format!(
        "a.example {{\n tls /c.pem /k.pem\n handle /public/* {{\n reverse_proxy app:1\n }}
         handle {{\n {LOGIN} reverse_proxy app:1\n }}\n}}"
    );
    let (import, config) = import(&site);
    let redirects_only = |config: &Config| {
        let mut routes = config.sites.iter().flat_map(|site| &site.routes);
        routes.all(|route| route.redirect.is_some() || route.path == "/public/")
    };
    assert!(redirects_only(&config), "{}", import.text);
    for part in [
        "# [[login]]",
        "# path = \"/api/authz/forward-auth\"",
        "# headers = [\"Remote-Groups\", \"Remote-User\"]",
        "# login = \"authelia-9091\"",
        "https://auth.example.com/?rd={url}",
    ] {
        assert!(import.text.contains(part), "{part} in {}", import.text);
    }
    // Only the path without a login of its own.
    assert_eq!(import.text.matches("# login = ").count(), 1);

    for (from, to) in [
        ("a.example", "http://a.example"),
        ("Remote-Groups", "Remote-Groups>X-Groups"),
        ("Remote-Groups", "Authorization"),
        ("uri /api", "uri {path}/api"),
        ("uri /api/authz/forward-auth", "header_up X-Key 1"),
        ("handle {", "handle_path /x/* {"),
        ("authelia:9091 {", "/x/* authelia:9091 {"),
    ] {
        assert!(site.contains(from), "{from}");
        let changed = super::import_text(&site.replacen(from, to, 1)).unwrap();
        assert!(redirects_only(&parse(&changed.text).unwrap()), "{to}");
        assert!(
            !changed.text.contains("[[login]]"),
            "{to}: {}",
            changed.text
        );
    }
}

#[test]
fn the_profile_for_the_key_exchange_is_named() {
    let (import, _) = import("a.example {\ntls {\n curves secp384r1\n }\nreverse_proxy b:1\n}");
    let expected = "curves: tls_profile decides";
    assert!(notes(&import).contains(expected), "{}", notes(&import));
}
