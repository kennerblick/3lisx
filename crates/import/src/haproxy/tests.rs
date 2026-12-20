use elisx_config::{Config, Route, Severity, parse, validate};

use super::import_text;
use crate::Import;

const FILES: [&str; 7] = [
    "/certs/",
    "/certs/a.example.pem",
    "/certs/b.example.pem",
    "/certs/b.example.pem.key",
    "/certs/_.c.example.pem",
    "/certs/a.example.pem.ocsp",
    "/single.pem",
];

/// The import and its active part, which must be valid.
fn import(text: &str) -> (Import, Config) {
    let import = import_text(text, &FILES).unwrap();
    let config = parse(&import.text).unwrap();
    assert_eq!(config.sites.len(), import.active_sites);
    if import.active_sites > 0 {
        let problems = validate(&config).into_iter();
        let errors: Vec<_> = problems.filter(|p| p.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "{errors:?}\n{}", import.text);
    }
    (import, config)
}

fn notes(import: &Import) -> String {
    let notes = import.notes.iter();
    notes.map(|note| format!("{note}\n")).collect()
}

/// A frontend for `a.example` with three backends.
fn frontend(content: &str) -> String {
    format!(
        "defaults\nmode http\nfrontend web\nbind *:80\nacl host hdr(host) -i a.example\n{content}\n\
         backend one\nserver s one:1\nbackend two\nserver s two:2\nbackend three\nserver s three:3"
    )
}

/// Every route of the active sites as `path target`.
fn describe(config: &Config) -> Vec<String> {
    let routes = config.sites.iter().flat_map(|site| &site.routes);
    let describe = |route: &Route| {
        let targets = [&route.upstream, &route.redirect];
        let target = targets.into_iter().flatten().next().unwrap();
        format!("{} {target}", route.path)
    };
    routes.map(describe).collect()
}

/// The routes for `a.example`. Empty if its site is not active.
fn routes(content: &str) -> Vec<String> {
    describe(&import(&frontend(&format!("use_backend three if !host\n{content}"))).1)
}

/// Every active site as `hosts listeners`.
fn sites(text: &str) -> Vec<String> {
    let (_, config) = import(text);
    let sites = config.sites.iter();
    let names = sites.map(|s| format!("{} {}", s.hosts.join("+"), s.listeners.join("+")));
    names.collect()
}

#[test]
fn the_first_condition_that_is_true_counts() {
    for (content, expected) in [
        ("default_backend one", &["/ one"][..]),
        (
            "use_backend two if { path_beg /api }\ndefault_backend one",
            &["/ one", "/api two"],
        ),
        // The second one never gets a request.
        (
            "use_backend two if host\nuse_backend three if { path_beg /api }",
            &["/ two"],
        ),
        (
            "acl api path_beg /v1 /v2\nacl api path /v3\nuse_backend two if host api\n\
             default_backend one",
            &["/ one", "/v1 two", "/v2 two", "/v3 two"],
        ),
        (
            "use_backend two unless { path_beg /a } or { path_beg /b }\ndefault_backend one",
            &["/ two", "/a one", "/b one"],
        ),
        (
            "use_backend two if !{ path_beg /a } || { ssl_fc }\ndefault_backend one",
            &["/ two", "/a one"],
        ),
        (
            "use_backend two if { path_reg ^/a/ } { dst_port 80 }\ndefault_backend one",
            &["/ one", "/a/ two"],
        ),
        ("use_backend two if FALSE\ndefault_backend one", &["/ one"]),
        // What is in both areas goes to the first one.
        (
            "use_backend two if { path_beg /a/b }\nuse_backend three if { path_beg /a }\n\
             default_backend one",
            &["/ one", "/a three", "/a/b two"],
        ),
        (
            "use_backend two if { path_beg -i /API }\ndefault_backend one",
            &["/ one", "/API two"],
        ),
    ] {
        assert_eq!(routes(content), expected, "{content}");
    }
}

#[test]
fn what_is_protected_never_becomes_active() {
    let refused = [
        "http-request deny",
        "http-request deny if { src 192.0.2.0/24 }",
        "http-request deny unless { src 192.0.2.0/24 }",
        "http-request deny if { path_beg /admin }",
        "http-request deny if { path_beg -i /admin }",
        "http-request deny if { path /admin } { method POST }",
        "http-request deny if { path_end .php }",
        "http-request deny if !{ hdr(x-key) abc }",
        "http-request deny if { unclosed",
        "http-request deny if ( path",
        "http-request deny if { path_beg /a } or",
        "http-request tarpit if unknown",
        "http-request auth unless { http_auth(users) }",
        "http-request return status 200 if { path /ok }",
        "http-request lua.check",
        "http-request set-path /x%[path]",
        "http-request replace-path /a/(.*) /\\1 if { path_beg /a }",
        "http-request set-header Host other",
        "http-request set-header X-User %[src]",
        "http-request del-header X-User",
        "http-request something-new",
        "http-response deny if { res.hdr(x) y }",
        "tcp-request connection reject if { src -f /blocked }",
        "tcp-request connection expect-proxy layer4",
        "filter spoe engine x",
        "option http-restrict-req-hdr-names reject",
        "option originalto",
        "use_backend three if { src 192.0.2.1 }",
        "use_backend three if { hdr_reg(host) ^a.*(?=x) }",
        "use_backend three if { path_beg /admin } { src 192.0.2.1 }",
        "use_backend missing if { path_beg /admin }",
        "use_backend %[path,map(/x)]",
        "redirect prefix https://b.example drop-query if { path_beg /a }",
        "redirect location /login if { path / }",
        "unique-id-header X-Id",
        "use-server s if TRUE",
        "something-new",
        "monitor-uri /",
        "use_backend two if { path_beg /a/ }\nhttp-request deny if { path /a }",
    ];
    for content in refused {
        let content = format!("{content}\ndefault_backend one");
        assert!(routes(&content).is_empty(), "{content}");
    }
    // Nobody reaches `/admin` with capitals through the usual backend.
    let content = "use_backend closed if { path_beg -i /admin }\ndefault_backend one\n\
                   backend closed\nhttp-request deny\nserver s three:3";
    assert!(routes(content).is_empty());
    let content = "http-request redirect location https://b.example/ if { path_beg /admin }
        http-request deny if { path_beg -i /admin }
        default_backend one";
    assert!(routes(content).is_empty());
    // HAProxy answers with status 503 there.
    assert!(routes("use_backend one if !{ path_beg /admin }").is_empty());
}

#[test]
fn rules_in_a_row_count_as_in_haproxy() {
    let content = "http-request allow if { path_beg /open }
        http-request deny
        default_backend one";
    assert_eq!(routes(content), ["/open one"]);
    // Rules come before redirects, and those before backends.
    let content = "use_backend two if { path_beg /a }
        redirect location https://b.example/ if { path_beg /a }
        http-request redirect prefix https://c.example if { path_beg /a/b }
        default_backend one";
    assert_eq!(
        routes(content),
        [
            "/ one",
            "/a https://b.example/",
            "/a/b https://c.example{uri}"
        ]
    );
    // Those of a backend only count there.
    let content = "use_backend four if { path_beg /a }\ndefault_backend one\nbackend four
        http-request redirect location https://b.example/ if { path_beg /a/b } or { path_beg /c }
        server s four:4";
    assert_eq!(
        routes(content),
        ["/ one", "/a four", "/a/b https://b.example/"]
    );
}

#[test]
fn harmless_settings_do_not_matter() {
    let content = "option httplog
        option forwardfor except 127.0.0.0/8
        no option httplog
        timeout client 5s
        maxconn 100
        capture request header Host len 20
        stick-table type ip size 1m expire 10s store http_req_rate(10s)
        http-request track-sc0 src
        http-request set-header X-Forwarded-Proto https if { ssl_fc }
        http-request set-header X-Forwarded-Port %[dst_port]
        http-request set-var(txn.a) src
        tcp-request inspect-delay 5s
        tcp-request content accept if { req.len gt 0 }
        errorfile 503 /etc/haproxy/errors/503.http
        compression algo gzip
        default_backend one
        use_backend three if !host";
    assert_eq!(routes(content), ["/ one"]);
    let (import, _) = import(&frontend(content));
    let notes = notes(&import);
    for part in [
        "differs: haproxy.cfg:9: timeout: the time limits",
        "not needed: haproxy.cfg:12: stick-table: only counts",
        "differs: haproxy.cfg:19: errorfile: 3lisx shows its own pages",
        "not needed: haproxy.cfg:7: option: 3lisx sets this header itself",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
}

#[test]
fn challenges_still_reach_their_backend() {
    let content = "acl acme path_beg /.well-known/acme-challenge/
        http-request redirect scheme https unless acme
        use_backend two if acme";
    let challenges = "/.well-known/acme-challenge/ two";
    assert_eq!(routes(content), ["/ https://{host}{uri}", challenges]);
}

#[test]
fn hosts_come_from_conditions() {
    let site = |condition: &str| sites(&frontend(&format!("use_backend one if {condition}")));
    for (condition, expected) in [
        ("host", &["a.example http"][..]),
        (
            "{ hdr(host) -i a.example b.example }",
            &["a.example+b.example http"],
        ),
        (
            "{ req.hdr(host),field(1,:),lower b.example }",
            &["b.example http"],
        ),
        (
            "{ hdr(host) -m str b.example b.example:80 }",
            &["b.example http"],
        ),
        (
            "{ hdr_dom(host) -i b.example }",
            &["*.b.example+b.example http"],
        ),
        ("{ hdr_end(host) -i .b.example }", &["*.b.example http"]),
        (r"{ hdr_reg(host) -i ^b\.example$ }", &["b.example http"]),
        // Never true for a name of a.example, which is the only one.
        ("{ hdr_beg(host) -i www. }", &[]),
        (
            "{ path_beg /a } !{ ssl_fc_sni b.example } host",
            &["a.example http"],
        ),
        ("{ hdr(host) B.example }", &[]),
        ("{ hdr(host) -i 192.0.2.1 }", &[]),
        ("{ hdr(host) -i a_b.example }", &[]),
    ] {
        assert_eq!(site(condition), expected, "{condition}");
    }
}

#[test]
fn hosts_without_a_fixed_name_have_a_note() {
    let text = frontend("use_backend one if host\nuse_backend two if { hdr_reg(host) ^x\\..*$ }");
    let (import, config) = import(&text);
    assert_eq!(describe(&config), ["/ one"]);
    let expected = "left out: haproxy.cfg:7: use_backend: only hosts with fixed names get a site";
    assert!(notes(&import).contains(expected), "{}", notes(&import));
}

#[test]
fn wildcards_do_not_answer_for_other_hosts() {
    let closed = "use_backend closed if { hdr(host) x.b.example }
        use_backend one if { hdr_end(host) .b.example }
        backend closed
        http-request deny if { src 192.0.2.1 }
        server s three:3";
    assert!(sites(&frontend(closed)).is_empty());
    let first = "use_backend two if { hdr(host) x.b.example }
        use_backend one if { hdr_end(host) .b.example }";
    let (_, config) = import(&frontend(first));
    assert_eq!(describe(&config), ["/ one", "/ two"]);
    // Other names that start like this are not known.
    let open = "use_backend two if { hdr_beg(host) admin. }
        use_backend one if { hdr_end(host) .b.example }";
    assert!(sites(&frontend(open)).is_empty());
}

#[test]
fn redirects_get_the_placeholders_of_3lisx() {
    for (rule, expected) in [
        ("scheme https", Some("https://{host}{uri}")),
        (
            "scheme https code 301 if !{ ssl_fc }",
            Some("https://{host}{uri}"),
        ),
        ("scheme http", None),
        (
            "prefix https://b.example code 301",
            Some("https://b.example{uri}"),
        ),
        ("prefix /", None),
        (
            "location https://b.example/new",
            Some("https://b.example/new"),
        ),
        ("location /new", Some("http://{host}/new")),
        ("location new", None),
        ("location //b.example", None),
        (
            "location https://%[hdr(host)]%[capture.req.uri]",
            Some("https://{host}{uri}"),
        ),
        (
            r"location https://%[req.hdr(host),regsub(^a\.,www.,i)]%[path]",
            Some("https://www.example{uri}"),
        ),
        ("location https://b.example%[path]?%[query]", None),
        ("location https://b.example/%[src]", None),
        ("location https://b.example/{a}", None),
        ("location https://b.example/ set-cookie A=1", None),
    ] {
        let content = format!("http-request redirect {rule}");
        let expected = expected.map(|target| format!("/ {target}"));
        assert_eq!(routes(&content), Vec::from_iter(expected), "{rule}");
    }
}

#[test]
fn https_gets_the_right_certificate() {
    let certificate = |bind: &str, host: &str| {
        let text = format!(
            "global\ncrt-base /certs\ndefaults\nmode http\nfrontend web\nbind :443 ssl {bind}\n\
             use_backend one if {{ hdr(host) {host} }}\nbackend one\nserver s one:1"
        );
        let (import, config) = import(&text);
        let found = config.certificates.first();
        let files = found.map(|c| format!("{:?} {:?}", c.chain, c.key).replace("Some", ""));
        files.ok_or_else(|| notes(&import))
    };
    for (bind, host, expected) in [
        (
            "crt /single.pem",
            "x.example",
            r#"("/single.pem") ("/single.pem")"#,
        ),
        (
            "crt a.example.pem alpn h2,http/1.1",
            "a.example",
            r#"("/certs/a.example.pem") ("/certs/a.example.pem")"#,
        ),
        (
            "crt /certs/",
            "b.example",
            r#"("/certs/b.example.pem") ("/certs/b.example.pem.key")"#,
        ),
        (
            "crt /single.pem crt /certs",
            "x.c.example",
            r#"("/certs/_.c.example.pem") ("/certs/_.c.example.pem")"#,
        ),
    ] {
        assert_eq!(certificate(bind, host).as_deref(), Ok(expected), "{bind}");
    }
    for (bind, host, message) in [
        ("crt /certs", "x.example", "names of the files do not say"),
        ("", "a.example", "there is none for this host"),
        (
            "crt /certs verify required",
            "a.example",
            "cannot ask visitors",
        ),
        (
            "crt /certs crt-list /list",
            "a.example",
            "list of certificates is missing",
        ),
        ("crt @store/a", "a.example", "only certificates from files"),
    ] {
        let notes = certificate(bind, host).unwrap_err();
        assert!(notes.contains(message), "{bind}: {notes}");
    }
}

#[test]
fn addresses_become_listeners() {
    let site = |bind: &str| {
        sites(&frontend("use_backend one if host").replace("bind *:80", &format!("bind {bind}")))
    };
    for (bind, expected) in [
        (":8080", &["a.example http-8080"][..]),
        (
            "192.0.2.1:80,192.0.2.2:80",
            &["a.example http-192.0.2.1+http-192.0.2.2"],
        ),
        (":::80 v6only", &["a.example http6"]),
        ("[::]:80 v4v6", &["a.example http+http6"]),
        ("/run/a.sock", &[]),
        ("*:80-90", &[]),
        ("name:80", &[]),
        ("*:80 accept-proxy", &[]),
        ("*:80 something-new", &[]),
        ("*:80 interface eth0", &[]),
    ] {
        assert_eq!(site(bind), expected, "{bind}");
    }
    // Nobody knows which of them HAProxy would choose.
    let twice = frontend("use_backend one if host")
        + "\nfrontend other\nbind 127.0.0.1:80\nuse_backend two if { hdr(host) a.example }";
    assert!(sites(&twice).is_empty());
}

#[test]
fn servers_become_upstreams() {
    let upstream = |content: &str| {
        let text = frontend("use_backend four if host") + "\nbackend four\n" + content;
        let (_, config) = import(&text);
        let upstream = config.upstreams.into_iter().next()?;
        let check = upstream.check;
        let check = check.map(|c| format!(" {} {} {}", c.path, c.status, c.interval_seconds));
        Some(upstream.servers.join(" ") + &check.unwrap_or_default())
    };
    for (content, expected) in [
        (
            "balance roundrobin\nserver a a:1 weight 2 maxconn 5\nserver b ipv4@b:2",
            Some("http://a:1 http://b:2"),
        ),
        ("server a [2001:db8::1]:80", Some("http://[2001:db8::1]:80")),
        ("server a 2001:db8::1:80", Some("http://[2001:db8::1]:80")),
        (
            "default-server ssl verify none\nserver a a:1\nserver b b:2 no-ssl",
            Some("http://b:2 https://a:1"),
        ),
        (
            "server a a:1\nserver b b:2 backup\nserver c c:3 disabled",
            Some("http://a:1"),
        ),
        ("server a a:1 check", Some("http://a:1")),
        (
            "option httpchk\nserver a a:1 check inter 5000",
            Some("http://a:1 / 200 5"),
        ),
        (
            "option httpchk HEAD /up HTTP/1.1\nhttp-check expect status 204\nserver a a:1 check",
            Some("http://a:1 /up 204 2"),
        ),
        (
            "option httpchk\nhttp-check send meth GET uri /up hdr Host x\nserver a a:1 check inter 1m",
            Some("http://a:1 /up 200 60"),
        ),
        ("server a a", None),
        ("server a a:+1", None),
        ("server a /run/a.sock", None),
        ("server a a:1 backup", None),
        ("server a a:1 send-proxy-v2", None),
        ("server a a:1 ssl crt /client.pem", None),
        ("server a a:1 proto fcgi", None),
        ("server a a:1 something-new", None),
        ("server-template a 5 a:1", None),
        ("", None),
    ] {
        assert_eq!(upstream(content).as_deref(), expected, "{content}");
    }
}

#[test]
fn headers_count_for_the_whole_site() {
    let content = "http-response set-header X-Frame-Options DENY
        http-response del-header Server
        http-response set-header X-Path %[path]
        http-response set-header X-Some a if { status 200 }
        http-response add-header X-More b
        http-after-response set-header Strict-Transport-Security \"max-age=1; preload\"
        http-response set-header Set-Cookie a=b
        use_backend four if host
        backend four
        http-response set-header X-Frame-Options SAMEORIGIN
        server s four:4";
    let (_, config) = import(&frontend(content));
    let headers = config.sites[0].headers.iter();
    let headers: Vec<_> = headers
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    let expected = [
        "Server=",
        "Strict-Transport-Security=max-age=1; preload",
        "X-Frame-Options=DENY",
    ];
    assert_eq!(headers, expected);
}

#[test]
fn own_pages_of_haproxy_lead_to_the_start_page() {
    let content = "monitor-uri /alive\nstats uri /stats\nstats auth admin:secret\n\
                   default_backend one";
    let expected = ["/ one", "/alive http://{host}/", "/stats http://{host}/"];
    assert_eq!(routes(content), expected);
    let (import, _) = import(&frontend(content));
    assert!(!(notes(&import) + &import.text).contains("secret"));
}

#[test]
fn defaults_count_for_what_follows() {
    let text = "defaults
            mode http
            http-response set-header X-A 1
        defaults strict from missing
            mode http
            http-request deny if { src 192.0.2.1 }
        defaults open
            mode http
        frontend web
            bind :80
            use_backend one if { hdr(host) a.example }
            use_backend two if { hdr(host) b.example }
        backend one from strict
            server s one:1
        backend two
            server s two:2";
    assert_eq!(sites(text), ["b.example http"]);
}

#[test]
fn what_is_not_http_is_only_reported() {
    let text = "frontend mail
            bind :25
            default_backend mail
        backend mail
            server s mail:25
        listen stats
            mode http
            bind :9000
            stats enable
        listen app
            mode http
            bind :80
            acl host hdr(host) a.example
            redirect scheme https if !host
            server s app:1
        listen old
            mode http
            disabled
            bind :81
            server s old:1
        backend unused
            mode http
            server s unused:1
        program other
            command other";
    let (import, config) = import(text);
    assert_eq!(describe(&config), ["/ app"]);
    let notes = notes(&import);
    for part in [
        "left out: haproxy.cfg:1: frontend: 3lisx only speaks HTTP, so \"mail\" still needs",
        "left out: haproxy.cfg:4: backend: 3lisx only speaks HTTP",
        "not needed: haproxy.cfg:6: listen: it only shows statistics",
        "left out: haproxy.cfg:10: listen: a site needs host names",
        "not needed: haproxy.cfg:16: listen: HAProxy does not use it, either",
        "left out: haproxy.cfg:21: backend: no host leads to this backend",
        "left out: haproxy.cfg:24: program: 3lisx does not start other programs",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
}

#[test]
fn mistakes_name_the_line() {
    for (text, expected) in [
        ("global\nlog \"a", "haproxy.cfg:2: a text is not closed"),
        ("\nmode http", "haproxy.cfg:2: there must be a section"),
        (
            "global\n.if defined(A)",
            "haproxy.cfg:2: the import cannot decide about \".if\"",
        ),
        (
            "global\nlog \"$A\"",
            "haproxy.cfg:2: the environment variable A is not set",
        ),
    ] {
        let message = import_text(text, &[]).unwrap_err();
        assert!(message.contains(expected), "{message}");
    }
    let text = "global\nsetenv A one\ndefaults\nmode http\nfrontend web\nbind :80\n\
                use_backend \"$A\" if { hdr(host) a.example }\nbackend one\nserver s one:1";
    assert_eq!(sites(text), ["a.example http"]);
}

#[test]
fn the_profile_for_the_key_exchange_is_named() {
    for setting in ["curves", "ecdhe"] {
        let (import, _) = import(&frontend(&format!(
            "bind *:443 ssl crt /certs {setting} secp384r1\nuse_backend one if host"
        )));
        let notes = notes(&import);
        assert!(notes.contains("tls_profile decides"), "{setting}: {notes}");
    }
}
