use elisx_config::{Config, Severity, parse, validate};

use super::import_texts;
use crate::Import;

const ENTRY_POINTS: &str = "
entryPoints:
  web: { address: ':80' }
  websecure: { address: ':443' }
certificatesResolvers:
  le: { acme: { email: secret-mail, storage: acme.json, httpChallenge: { entryPoint: web } } }
";

const PARTS: &str = "
  services:
    app: { loadBalancer: { servers: [ { url: 'http://app:3000' } ] } }
    admin: { loadBalancer: { servers: [ { url: 'http://admin' } ] } }
  middlewares:
    auth: { basicAuth: { users: [ 'me:secret-hash' ] } }
    https: { redirectScheme: { scheme: https, permanent: true } }
    strip: { stripPrefix: { prefixes: [ /api ] } }
    frame: { headers: { frameDeny: true, customResponseHeaders: { Server: '' } } }
    sts: { headers: { stsSeconds: 60, stsPreload: true } }
    limit: { rateLimit: { average: 90, period: 1m, burst: 5 } }
    size: { buffering: { maxRequestBodyBytes: 2000000 } }
    both: { chain: { middlewares: [ frame, auth ] } }
    loop: { chain: { middlewares: [ loop ] } }
    unknown: { plugin: { waf: {} } }
    forged: { headers: { customRequestHeaders: { X-User: admin } } }
";

/// The import and its active part, which must be valid after agreeing to the terms.
fn import_files(files: &[(&str, &str)]) -> (Import, Config) {
    let import = import_texts(files).unwrap();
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

fn import(routers: &str) -> (Import, Config) {
    let dynamic = format!("http:\n{PARTS}\n  routers:\n{routers}");
    import_files(&[("traefik.yml", ENTRY_POINTS), ("dynamic.yml", &dynamic)])
}

fn compose(text: &str) -> (Import, Config) {
    import_files(&[("traefik.yml", ENTRY_POINTS), ("compose.yml", text)])
}

fn notes(import: &Import) -> String {
    import
        .notes
        .iter()
        .map(|note| format!("{note}\n"))
        .collect()
}

/// The active sites, as `hosts listeners: path target, path target`.
fn sites(config: &Config) -> Vec<String> {
    let describe = |site: &elisx_config::Site| {
        let routes = site.routes.iter().map(|route| {
            let target = route.upstream.as_ref().or(route.redirect.as_ref());
            format!("{} {}", route.path, target.unwrap())
        });
        let routes: Vec<String> = routes.collect();
        let (hosts, listeners) = (site.hosts.join("+"), site.listeners.join("+"));
        format!("{hosts} {listeners}: {}", routes.join(", "))
    };
    config.sites.iter().map(describe).collect()
}

#[test]
fn routers_become_sites() {
    let (import, config) = import(
        "    a: { rule: 'Host(`a.example`) || Host(`b.example`)', service: app, entryPoints: [web] }
    b: { rule: 'Host(`a.example`, `b.example`) && PathPrefix(`/admin/`)', service: admin, entryPoints: [web] }
    c: { rule: 'PathPrefix(`/every/`)', service: admin, entryPoints: [web] }
    d: { rule: 'Host(`c.example`)', service: app, entryPoints: [web], middlewares: [https] }",
    );
    assert_eq!(
        sites(&config),
        [
            "a.example+b.example http: / app, /admin/ admin",
            "c.example http: / https://{host}{uri}, /every/ admin",
        ]
    );
    let servers: Vec<_> = config
        .upstreams
        .iter()
        .map(|u| u.servers.join(" "))
        .collect();
    assert_eq!(servers, ["http://admin:80", "http://app:3000"]);
    assert_eq!(import.inactive_sites, 0);
    assert!(notes(&import).contains("routers.c: \"a\" always comes first for \"a.example\""));
}

#[test]
fn what_is_protected_never_becomes_active() {
    for middleware in [
        "auth",
        "both",
        "strip",
        "unknown",
        "forged",
        "loop",
        "missing",
        "auth@docker",
    ] {
        let (alone, config) = import(&format!(
            "    a: {{ rule: 'Host(`a.example`)', service: app, entryPoints: [web], middlewares: [{middleware}] }}"
        ));
        assert!(config.sites.is_empty(), "{middleware}");
        assert!(notes(&alone).contains("left out: "), "{middleware}");

        let (below, config) = import(&format!(
            "    a: {{ rule: 'Host(`a.example`)', service: app, entryPoints: [web] }}
    b: {{ rule: 'Host(`a.example`) && PathPrefix(`/admin`)', service: admin, entryPoints: [web], middlewares: [{middleware}] }}"
        ));
        assert!(config.sites.is_empty(), "{middleware}");
        assert_eq!(below.inactive_sites, 1, "{middleware}");
        assert!(below.text.contains("# - dynamic.yml:"), "{}", below.text);
    }
}

#[test]
fn conditions_that_are_not_possible_leave_a_doubt() {
    for (rule, is_active) in [
        ("Host(`a.example`) && Method(`POST`)", false),
        ("Host(`a.example`) && PathRegexp(`^/x`)", false),
        ("Host(`a.example`) && !PathPrefix(`/x`)", false),
        ("HostRegexp(`^[a-z]+[.]example$`)", false),
        ("ClientIP(`10.0.0.1`) && PathPrefix(`/admin`)", false),
        ("nonsense that is not a rule at all", false),
        ("HostSNI(`*`)", true),
        ("Host(`b.example`) && Method(`POST`)", true),
    ] {
        let (import, config) = import(&format!(
            "    a: {{ rule: 'Host(`a.example`)', service: app, entryPoints: [web] }}
    b: {{ rule: '{rule}', service: admin, entryPoints: [web] }}"
        ));
        assert_eq!(
            config.sites.len() == 1,
            is_active,
            "{rule}\n{}",
            import.text
        );
        assert!(notes(&import).contains("rule: only Host"), "{rule}");
    }
}

#[test]
fn the_priority_decides() {
    let with_priority = |priority: i64| {
        import(&format!(
            "    a: {{ rule: 'Host(`a.example`)', service: app, entryPoints: [web] }}
    b: {{ rule: 'Host(`a.example`) && PathPrefix(`/b/`)', service: admin, entryPoints: [web], middlewares: [auth], priority: {priority} }}"
        ))
    };
    let (never_reached, config) = with_priority(1);
    assert_eq!(sites(&config), ["a.example http: / app"]);
    assert!(notes(&never_reached).contains("\"a\" always comes first"));
    let same_as_the_other = 17;
    for priority in [0, same_as_the_other, 100] {
        assert!(with_priority(priority).1.sites.is_empty(), "{priority}");
    }
}

#[test]
fn wildcards_do_not_replace_missing_hosts() {
    let (import, config) = import(
        "    a: { rule: 'Host(`*.example`)', service: app, entryPoints: [web] }
    b: { rule: 'Host(`admin.example`)', service: admin, entryPoints: [web], middlewares: [auth] }",
    );
    assert!(config.sites.is_empty(), "{}", import.text);
    assert!(
        import
            .text
            .contains("requests for \"admin.example\" would reach it")
    );
}

#[test]
fn https_gets_a_certificate() {
    let router = "    a: { rule: 'Host(`a.example`)', service: app, entryPoints: [websecure], tls: { certResolver: le } }";
    let (automatic, config) = import(router);
    assert!(automatic.text.contains("terms_of_service_agreed = false"));
    assert!(config.certificates[0].acme);
    assert_eq!(config.sites[0].certificate.as_deref(), Some("a.example"));

    let (unknown, config) = import(&router.replace("le }", "other }"));
    assert!(config.sites.is_empty(), "{}", unknown.text);
    let (wildcard, config) = import(&router.replace("a.example", "*.example"));
    assert!(config.sites.is_empty() && wildcard.inactive_sites == 1);

    let own = router.replace("{ certResolver: le }", "{}");
    let (none, config) = import(&own);
    assert!(config.sites.is_empty() && none.inactive_sites == 1);
    let file = "{ certFile: /certs/a.pem, keyFile: /certs/a.key }";
    let (_, config) = import(&format!("{own}\ntls: {{ certificates: [ {file} ] }}"));
    assert_eq!(
        config.certificates[0].chain.as_deref(),
        Some("/certs/a.pem")
    );
    let inline = "{ certFile: \"-----BEGIN\\nsecret\", keyFile: \"secret\" }";
    let (_, config) = import(&format!("{own}\ntls: {{ certificates: [ {inline} ] }}"));
    assert!(config.sites.is_empty());
    let (_, config) = import(&format!(
        "{own}\ntls: {{ certificates: [ {file}, {{ certFile: /b, keyFile: /b }} ] }}"
    ));
    assert!(config.sites.is_empty(), "nobody knows which one");
}

#[test]
fn certificates_of_visitors_are_not_possible() {
    let file = "certificates: [ { certFile: /a, keyFile: /b } ]";
    let client = "clientAuth: { caFiles: [ /ca ], clientAuthType: RequireAndVerifyClientCert }";
    for (router, options, is_active) in [
        ("{}", "default: { minVersion: VersionTLS12 }", true),
        (
            "{}",
            "default: { clientAuth: { clientAuthType: NoClientCert } }",
            true,
        ),
        ("{}", "default: { CLIENT }", false),
        ("{ options: mtls }", "mtls: { CLIENT }", false),
        ("{ options: mtls }", "other: { CLIENT }", false),
        ("{}", "default: { somethingNew: true }", false),
    ] {
        let options = options.replace("CLIENT", client);
        let (import, _) = import(&format!(
            "    a: {{ rule: 'Host(`a.example`)', service: app, entryPoints: [websecure], tls: {router} }}
tls: {{ {file}, options: {{ {options} }} }}"
        ));
        assert_eq!(import.active_sites == 1, is_active, "{}", import.text);
    }
}

#[test]
fn entry_points_have_effects_on_their_routers() {
    let entry_points = "
entryPoints:
  web:
    address: ':80'
    http: { redirections: { entryPoint: { to: websecure, permanent: true } } }
  websecure:
    address: ':8443'
    http: { tls: { certResolver: le }, middlewares: [ frame@file ] }
  udp: { address: ':53/udp' }
  traefik: { address: ':8080' }
certificatesResolvers: { le: { acme: { caServer: 'https://ca.example/dir', tlsChallenge: {} } } }
";
    let dynamic =
        format!("http:\n{PARTS}\n  routers:\n    a: {{ rule: 'Host(`a.example`)', service: app }}");
    let (import, config) = import_files(&[("a.yml", entry_points), ("b.yml", &dynamic)]);
    assert_eq!(
        sites(&config),
        [
            "a.example http: / https://{host}:8443{uri}",
            "a.example https-8443: / app",
        ]
    );
    assert_eq!(config.sites[1].headers["X-Frame-Options"], "DENY");
    assert_eq!(config.acme.unwrap().directory, "https://ca.example/dir");
    assert!(notes(&import).contains("entryPoints.udp: only TCP"));

    for (from, to) in [
        ("frame@file", "auth@file"),
        ("to: websecure", "to: missing"),
        (
            "address: ':8443'",
            "address: ':8443'\n    proxyProtocol: { insecure: true }",
        ),
        (
            "address: ':8443'",
            "address: ':8443'\n    somethingNew: true",
        ),
    ] {
        let entry_points = entry_points.replace(from, to);
        let (_, config) = import_files(&[("a.yml", &entry_points), ("b.yml", &dynamic)]);
        let has_app = sites(&config).iter().any(|site| site.contains("/ app"));
        assert_eq!(has_app, to == "to: missing", "{to}");
        assert!(
            !sites(&config)
                .iter()
                .any(|site| site.contains("http: / app"))
        );
    }
}

#[test]
fn settings_count_for_whole_sites() {
    let (_, config) = import(
        "    a: { rule: 'Host(`a.example`)', service: app, entryPoints: [web], middlewares: [frame, sts, limit, size] }",
    );
    let site = &config.sites[0];
    assert_eq!(site.headers["X-Frame-Options"], "DENY");
    assert_eq!(site.headers["Server"], "");
    assert_eq!(site.headers.len(), 2, "HSTS is only for HTTPS");
    assert_eq!(site.max_body_mib, Some(2));
    let limit = site.limit.as_ref().unwrap();
    assert_eq!((limit.requests_per_second, limit.burst), (2, 5));

    let (import, config) = import(
        "    a: { rule: 'Host(`a.example`)', service: app, entryPoints: [web], middlewares: [frame] }
    b: { rule: 'Host(`a.example`) && PathPrefix(`/b/`)', service: app, entryPoints: [web] }",
    );
    assert!(config.sites[0].headers.is_empty());
    assert!(notes(&import).contains("only taken over for a whole site"));
}

#[test]
fn labels_of_containers_are_read() {
    let (import, config) = compose(
        "
services:
  app:
    labels:
      - traefik.enable=true
      - traefik.http.routers.app.rule=Host(`app.example`)
      - traefik.http.routers.app.entrypoints=web,websecure
      - traefik.http.routers.app.tls=true
      - traefik.http.routers.app.tls.certresolver=le
      - traefik.http.services.app.loadbalancer.server.port=3000
  other:
    deploy:
      labels:
        traefik.http.routers.other.rule: Host(`other.example`)
        traefik.http.routers.other.entrypoints: web
        traefik.http.services.x.loadBalancer.server.port: 80
  closed:
    labels: [ 'traefik.http.routers.c.rule=Host(`c.example`)', 'traefik.http.routers.c.entrypoints=web',
      'traefik.http.routers.c.middlewares=m', 'traefik.http.middlewares.m.basicauth.users=me:$$secret',
      'traefik.http.services.c.loadbalancer.server.port=80' ]
  off: { labels: [ traefik.enable=false, 'traefik.http.routers.o.rule=Host(`o.example`)' ] }
  no-port: { labels: [ 'traefik.http.routers.n.rule=Host(`n.example`)', 'traefik.http.routers.n.entrypoints=web' ] }
  database: { image: postgres, environment: { PASSWORD: '${PASSWORD}' } }
",
    );
    assert_eq!(
        sites(&config),
        ["app.example https: / app", "other.example http: / x"]
    );
    let notes = notes(&import);
    for part in [
        "compose.yml:6: traefik.http.routers.app: \"web\" becomes a listener for HTTP",
        "traefik.http.middlewares.m.basicauth: 3lisx cannot keep visitors out",
        "not needed: compose.yml:21: traefik.enable: Traefik does not use this container",
        "traefik.http.routers.n: only the image knows the port",
        "traefik.http.routers.n: \"n.example\" is missing on \"web\"",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
}

#[test]
fn a_single_compose_file_can_be_enough() {
    let (import, config) = import_files(&[(
        "compose.yml",
        "
x-labels: &labels
  traefik.enable: 'true'
services:
  traefik:
    image: traefik:v3
    environment: [ TRAEFIK_LOG_LEVEL=DEBUG ]
    command:
      - --providers.docker=true
      - --providers.docker.exposedbydefault=false
      - --entryPoints.web.address=:80
      - --api.insecure
  app:
    labels:
      <<: *labels
      traefik.http.routers.app.rule: Host(`app.example`)
      traefik.http.services.app.loadbalancer.server.port: 3000
  hidden:
    labels:
      traefik.http.routers.hidden.rule: Host(`hidden.example`)
",
    )]);
    assert_eq!(sites(&config), ["app.example http: / app"]);
    let notes = notes(&import);
    for part in ["environment[0]: settings from", "--api: 3lisx has its own"] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
}

#[test]
fn toml_is_possible() {
    let (import, config) = import_files(&[(
        "traefik.toml",
        "
[entryPoints.web]
address = \":80\"

[http.routers.a]
rule = \"Host(`a.example`)\"
service = \"app\"

[[http.services.app.loadBalancer.servers]]
url = \"http://app:1/\"
weight = 3
",
    )]);
    assert_eq!(sites(&config), ["a.example http: / app"]);
    let weight = "traefik.toml:11: http.services.app.loadBalancer.servers[0].weight: all servers";
    assert!(notes(&import).contains(weight), "{}", notes(&import));
}

#[test]
fn services_need_simple_servers() {
    for (service, expected) in [
        (
            "loadBalancer: { servers: [ { url: 'https://b' } ], healthCheck: { path: /up, interval: 1m30s } }",
            Some("https://b:443"),
        ),
        (
            "loadBalancer: { servers: [ { url: 'http://b/path' } ] }",
            None,
        ),
        ("loadBalancer: { servers: [ { url: 'h2c://b' } ] }", None),
        (
            "loadBalancer: { servers: [ { url: 'http://me:secret@b' } ] }",
            None,
        ),
        ("loadBalancer: { servers: [] }", None),
        (
            "loadBalancer: { servers: [ { url: 'http://b' } ], somethingNew: true }",
            None,
        ),
        (
            "loadBalancer: { servers: [ { url: 'http://b' } ] }, middlewares: [ auth ]",
            None,
        ),
        ("weighted: { services: [ { name: app } ] }", None),
    ] {
        let text = format!(
            "http:\n  routers: {{ a: {{ rule: 'Host(`a.example`)', service: s, entryPoints: [web] }} }}\n  services: {{ s: {{ {service} }} }}"
        );
        let (import, config) = import_files(&[("a.yml", ENTRY_POINTS), ("b.yml", &text)]);
        let server = config.upstreams.first().map(|u| u.servers[0].as_str());
        assert_eq!(server, expected, "{service}\n{}", notes(&import));
        if let Some(check) = config.upstreams.first().and_then(|u| u.check.as_ref()) {
            assert_eq!((check.path.as_str(), check.interval_seconds), ("/up", 90));
        }
    }
}

#[test]
fn files_that_cannot_be_read_are_refused() {
    let label = "services: { a: { labels: [ 'traefik.http.routers.a.rule=Host(`${NAME}`)' ] } }";
    let bomb = (1..30).fold("a0: &a0 [x, x]".to_owned(), |text, n| {
        let before = n - 1;
        format!("{text}\na{n}: &a{n} [*a{before}, *a{before}]")
    });
    let deep = "[".repeat(100_000);
    for (text, expected) in [
        (label, "compose config"),
        ("a: 1\na: 2", "a.yml:2: \"a\" appears twice"),
        ("http: {}\nHTTP: {}", "\"HTTP\" appears twice"),
        ("http: [", "a.yml:"),
        ("a: *b", "a.yml:1: "),
        ("a: 1\n---\nb: 1", "only one document"),
        ("apiVersion: v1\nkind: Service", "Kubernetes"),
        ("http: {}", "there are no entry points"),
        ("", "there are no entry points"),
        (&bomb, "too many settings"),
        (&deep, "a.yml:"),
    ] {
        let message = import_texts(&[("a.yml", text)]).unwrap_err();
        assert!(message.contains(expected), "{message}");
    }
    let different = "http: { middlewares: { a: { compress: {} } } }";
    let files = [
        ("a.yml", different),
        ("b.yml", "http: { middlewares: { a: { retry: {} } } }"),
    ];
    let message = import_texts(&files).unwrap_err();
    assert!(message.contains("b.yml:1: \"a\" is already defined differently at a.yml:1"));
}

#[test]
fn only_what_is_lost_has_a_note_that_nothing_corresponds() {
    let routers = "    a: { rule: 'Host(`a.example`)', service: app, entryPoints: [web] }
    b: { rule: 'Host(`b.example`)', service: app, entryPoints: [other], tls: { certResolver: le } }";
    let (import, config) = import(routers);
    assert_eq!(config.sites.len(), 1);
    let notes = notes(&import);
    assert!(
        notes.contains("the files do not define \"other\""),
        "{notes}"
    );
    assert!(!notes.contains("nothing that corresponds"), "{notes}");
    let routers = "    a: { rule: 'PathPrefix(`/a`)', service: app, middlewares: [strip], tls: { certResolver: le } }";
    let notes = self::notes(&self::import(routers).0);
    assert!(notes.contains("a site needs host names"), "{notes}");
    assert!(!notes.contains("nothing that corresponds"), "{notes}");
}

#[test]
fn the_profile_for_the_key_exchange_is_named() {
    let router =
        "    a: { rule: 'Host(`a.example`)', service: app, entryPoints: [websecure], tls: {} }";
    let options = "tls: { options: { default: { curvePreferences: [ CurveP384 ] } } }";
    let (import, _) = import(&format!("{router}\n{options}"));
    let found = notes(&import);
    assert!(found.contains("tls_profile decides"), "{found}");
}
