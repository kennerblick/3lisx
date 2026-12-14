use elisx_config::{Config, Severity, parse, validate};

use super::import_text;
use crate::{Import, Level};

/// The import and its active part, which must always be valid.
fn import(servers: &str) -> (Import, Config) {
    let import = import_text(&format!("events {{}}\nhttp {{\n{servers}\n}}")).unwrap();
    let config = parse(&import.text).unwrap();
    if import.active_sites > 0 {
        let problems = validate(&config).into_iter();
        let errors: Vec<_> = problems.filter(|p| p.severity == Severity::Error).collect();
        assert!(errors.is_empty(), "{errors:?}\n{}", import.text);
    }
    (import, config)
}

/// The routes of a single site, as `path kind target`.
fn routes(server: &str) -> Vec<String> {
    let (_, config) = import(&format!("server {{ server_name a.example; {server} }}"));
    let routes = config.sites.iter().flat_map(|site| &site.routes);
    let describe = |route: &elisx_config::Route| {
        let actions = [
            ("upstream", &route.upstream),
            ("root", &route.root),
            ("redirect", &route.redirect),
        ];
        let action = actions
            .iter()
            .find_map(|(kind, target)| Some((kind, target.as_ref()?)));
        let (kind, target) = action.unwrap();
        format!("{} {kind} {target}", route.path)
    };
    routes.map(describe).collect()
}

/// Whether the site exists, but only commented out.
fn is_commented_out(server: &str) -> bool {
    let (import, config) = import(&format!("server {{ server_name a.example; {server} }}"));
    assert_eq!(import.active_sites, config.sites.len());
    assert!(import.notes.iter().any(|note| note.level == Level::LeftOut));
    import.inactive_sites == 1 && config.sites.is_empty()
}

fn notes(import: &Import) -> String {
    let notes = import.notes.iter().map(|note| format!("{note}\n"));
    notes.collect()
}

#[test]
fn proxies_files_and_redirects_are_translated() {
    assert_eq!(
        routes(
            "root /var/www;
             location / { proxy_pass http://app:3000; }
             location /api/ { proxy_pass http://app:3000/api/; }
             location ^~ /static/ { }
             location /media/ { alias /srv/media/; }
             location = /old { return 301 https://$host/new; }"
        ),
        [
            "/ upstream app-3000",
            "/api/ upstream app-3000",
            "/static/ root /var/www",
            "/media/ root /srv",
            "/old redirect https://{host}/new",
        ]
    );
}

#[test]
fn files_are_delivered_where_no_location_fits() {
    assert_eq!(routes("root /var/www;"), ["/ root /var/www"]);
    assert_eq!(
        routes("root /srv; try_files $uri $uri/ =404; location /a/ { root /b; }"),
        ["/a/ root /b", "/ root /srv"]
    );
    assert!(routes("root html;").is_empty());
    assert!(routes("root /srv/$host;").is_empty());
}

#[test]
fn usual_redirects_are_understood() {
    let target = ["/ redirect https://{host}{uri}"];
    for server in [
        "return 301 https://$host$request_uri;",
        "return 301 https://${host}${request_uri};",
        "return https://$http_host$uri$is_args$args;",
        "location / { return 308 https://$host$request_uri; }",
        "rewrite ^ https://$host$request_uri? permanent;",
        "rewrite ^(.*)$ https://$host$1 permanent;",
        "rewrite ^/(.*)$ https://$host/$1 redirect;",
        "if ($host = a.example) { return 301 https://$host$request_uri; } return 404;",
        "if ($host = \"a.example\") { return 301 https://$host$request_uri; } return 404;",
    ] {
        assert_eq!(routes(server), target, "{server}");
    }
    assert_eq!(
        routes("return 302 /start;"),
        ["/ redirect http://{host}/start"]
    );
    assert_eq!(
        routes("return 301 https://$server_name/;"),
        ["/ redirect https://a.example/"]
    );
    for server in [
        "return 301 https://$foo/;",
        "return 301 \"https://a.example/{uri}\";",
        "listen 8080; return 301 /start;",
        "listen 8080; return 301 http://$http_host/start;",
    ] {
        assert!(routes(server).is_empty(), "{server}");
    }
}

/// Each of them would answer a request that NGINX refuses or treats differently.
#[test]
fn nothing_becomes_accessible() {
    const PROXY: &str = "location / { proxy_pass http://app; }";
    for closed in [
        "auth_basic Private; auth_basic_user_file /etc/users;",
        "auth_request /login;",
        "allow 10.0.0.0/8; deny all;",
        "deny 192.0.2.1;",
        "internal;",
        "return 403;",
        "limit_except GET { deny all; }",
        "if ($http_x = y) { return 403; }",
        "auth_jwt on;",
        "some_unknown_setting;",
        "proxy_set_header X-User \"\";",
        "fastcgi_pass 127.0.0.1:9000;",
        "proxy_pass http://other/changed/;",
        "proxy_pass http://$backend;",
    ] {
        let inner = format!("location /admin {{ {closed} }}");
        assert!(is_commented_out(&format!("{PROXY} {inner}")), "{closed}");
        assert!(is_commented_out(&format!("{inner} {PROXY}")), "{closed}");
        let pattern = format!("{PROXY} location ~ ^/admin {{ {closed} }}");
        assert!(is_commented_out(&pattern), "{closed}");
        let alone = format!("location /public/ {{ root /srv; }} {inner}");
        assert_eq!(routes(&alone), ["/public/ root /srv"], "{closed}");
    }
    for server in [
        "location / { root /srv; } location ~ \\.php$ { fastcgi_pass unix:/run/php; }",
        "root /srv; location ~ \\.php$ { fastcgi_pass unix:/run/php; }",
        "location / { proxy_pass http://app; } location ~ /\\.ht { deny all; }",
        "location / { deny all; } location = /a { root /srv; }",
        "location = / { return 301 http://b/; } location / { root /srv; }",
        "location /a { root /b; } location /a/ { proxy_pass http://app; }",
        "root /srv; error_page 404 /a.php; location = /a.php { fastcgi_pass unix:/run/php; }",
        "location / { root /srv; location ~ \\.php$ { fastcgi_pass unix:/run/php; } }",
        "modsecurity on; location / { root /srv; }",
        "if ($http_user_agent ~ bad) { return 403; } location / { root /srv; }",
        "listen 443 ssl; location / { root /srv; }",
    ] {
        assert!(is_commented_out(server), "{server}");
    }
    let (import, _) = import("modsecurity on; server { server_name a; root /srv; }");
    assert_eq!((import.active_sites, import.inactive_sites), (0, 1));
}

#[test]
fn protected_servers_are_left_out() {
    for closed in ["auth_basic x;", "deny all;", "ssl_verify_client on;"] {
        let server = format!("{closed} location / {{ root /srv; }}");
        assert!(routes(&server).is_empty());
        assert!(!is_commented_out(&server));
    }
    let open = "auth_basic x; location / { root /a; } location /b/ { auth_basic off; root /b; }";
    assert_eq!(routes(open), ["/b/ root /b"]);
    assert!(is_commented_out(
        "deny all; location /a/ { allow all; root /a; } location /a/b/ { deny all; root /a; }"
    ));
}

#[test]
fn harmless_patterns_do_not_matter() {
    let files = "root /srv;
        location ~ /\\.ht { deny all; }
        location = /old { return 301 http://b.example/; }
        location ~* \\.(css|js)$ { expires 30d; access_log off; }
        error_page 404 /404.html;
        location = /404.html { internal; }";
    assert_eq!(
        routes(files),
        ["/old redirect http://b.example/", "/ root /srv"]
    );
    let proxy =
        "root /srv; location / { proxy_pass http://app; } location ~ \\.css$ { expires 1d; }";
    assert!(is_commented_out(proxy), "NGINX delivers these files itself");
}

#[test]
fn addresses_become_listeners() {
    let (import, config) = import(
        "ssl_certificate a.pem; ssl_certificate_key /keys/a.key;
         server { listen 80; listen [::]:80; server_name a.example .b.example; return 301 https://$host$request_uri; }
         server { listen 443 ssl http2 default_server; listen [::]:443 ssl; server_name a.example; root /a; }
         server { listen 443 ssl; server_name a.example c.example ~^d; root /c; }
         server { listen 10.0.0.1:443 ssl; server_name e.example; root /e; }
         server { listen 127.0.0.1:8080; listen unix:/run/x; server_name f.example; root /f; }
         server { listen 80 default_server; server_name _; return 444; }",
    );
    let listeners: Vec<_> = config
        .listeners
        .iter()
        .map(|l| format!("{} {}", l.name, l.address))
        .collect();
    assert_eq!(
        listeners,
        [
            "http 0.0.0.0:80",
            "https 0.0.0.0:443",
            "http-127.0.0.1-8080 127.0.0.1:8080",
            "http6 [::]:80",
            "https6 [::]:443",
        ]
    );
    let hosts: Vec<_> = config
        .sites
        .iter()
        .map(|site| site.hosts.join(" "))
        .collect();
    assert_eq!(
        hosts,
        [
            "a.example b.example *.b.example",
            "a.example",
            "c.example",
            "f.example"
        ]
    );
    assert_eq!(config.certificates.len(), 1);
    let certificate = &config.certificates[0];
    assert_eq!(certificate.chain.as_deref(), Some("/etc/nginx/a.pem"));
    assert_eq!(certificate.key.as_deref(), Some("/keys/a.key"));
    let notes = notes(&import);
    for expected in [
        "left out: nginx.conf:6: server_name: \"a.example\" already belongs",
        "left out: nginx.conf:6: server_name: invalid host name \"~^d\"",
        "left out: nginx.conf:7: listen: another server",
        "left out: nginx.conf:8: listen: only a port",
        "left out: nginx.conf:9: server: a site needs host names",
        "differs: nginx.conf:5: listen: requests for unknown hosts",
        "differs: nginx.conf:5: listen: only TLS 1.3",
    ] {
        assert!(notes.contains(expected), "{expected}\n{notes}");
    }
}

#[test]
fn groups_of_servers_are_kept() {
    let (import, config) = import(
        "upstream app { least_conn; server 10.0.0.1:8080 weight=3; server app.internal;
             server 10.0.0.1:8080; server 10.0.0.3 backup; server 10.0.0.4 down; keepalive 8; }
         upstream unused { server 10.0.0.9; }
         server { server_name a.example; location / { proxy_pass http://app; } }
         server { server_name b.example; location / { proxy_pass https://app/; } }",
    );
    let servers: Vec<_> = config
        .upstreams
        .iter()
        .map(|u| u.servers.join(" "))
        .collect();
    assert_eq!(
        servers,
        [
            "http://10.0.0.1:8080 http://app.internal:80",
            "https://10.0.0.1:8080 https://app.internal:80",
        ]
    );
    let notes = notes(&import);
    for expected in [
        "weight",
        "least_conn",
        "keepalive",
        "upstream: nothing",
        "emergencies",
    ] {
        let expected = expected.replace("weight", "server: all servers get the same share");
        assert!(notes.contains(&expected), "{expected}\n{notes}");
    }
}

#[test]
fn settings_of_the_site_are_inherited_as_in_nginx() {
    let (_, config) = import(
        "add_header X-Outer a; client_max_body_size 1500k;
         limit_req_zone $binary_remote_addr zone=slow:10m rate=90r/m;
         server { server_name a.example; location / { proxy_pass http://app; } }
         server { server_name b.example; client_max_body_size 1g; location / {
             add_header X-Inner b always; proxy_hide_header X-Powered-By;
             limit_req zone=slow burst=9 nodelay; proxy_pass http://app; } }
         server { server_name c.example; client_max_body_size 0;
             location / { proxy_pass http://app; add_header X-Inner c; }
             location /files/ { root /srv; } }",
    );
    let site = |number: usize| &config.sites[number];
    let headers = |number: usize| {
        let headers = site(number).headers.iter();
        headers
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
    };
    assert_eq!(headers(0), ["X-Outer=a"]);
    assert_eq!(headers(1), ["X-Inner=b", "X-Powered-By="]);
    assert_eq!(headers(2), ["X-Outer=a"]);
    let limits: Vec<_> = config.sites.iter().map(|site| site.max_body_mib).collect();
    assert_eq!(limits, [Some(2), Some(1024), None]);
    let limit = site(1).limit.as_ref().unwrap();
    assert_eq!((limit.requests_per_second, limit.burst), (2, 10));
    assert!(site(0).limit.is_none());

    let (_, config) = import("server { server_name a; location / { proxy_pass http://app; } }");
    assert_eq!(config.sites[0].max_body_mib, Some(1), "default of NGINX");
}

#[test]
fn every_setting_that_is_not_translated_has_a_note() {
    let (import, _) = import(
        "gzip on;
         proxy_cache_path /tmp/x keys_zone=a:1m;
         server {
         server_name a.example;
         location / {
         proxy_pass https://app;
         proxy_set_header X-Real-IP $remote_addr;
         proxy_read_timeout 300;
         add_header Set-Cookie a=b;
         add_header X-Time $time;
         expires 1d;
         }
         }",
    );
    assert_eq!(import.active_sites, 1);
    let notes = notes(&import);
    for line in [1, 3, 4, 8, 9, 10, 11, 12, 13] {
        assert!(notes.contains(&format!(":{line}: ")), "{line}\n{notes}");
    }
    assert!(!import.text.contains("Set-Cookie"));
}

/// Secrets can be in there by mistake.
#[test]
fn values_are_not_repeated() {
    let (import, _) = import(
        "server { server_name a.example; location / {
             proxy_set_header Authorization \"Basic c2VjcmV0\";
             proxy_pass http://user:c2VjcmV0@app; } }",
    );
    assert!(!notes(&import).contains("c2VjcmV0"));
    assert!(!import.text.contains("c2VjcmV0"));
}

#[test]
fn comments_cannot_be_left_by_strange_names() {
    let (import, config) =
        import("server { server_name a.example; root /srv; \"x\\n[admin]\" y; }");
    assert_eq!(import.inactive_sites, 1);
    assert!(config.admin.is_none() && config.sites.is_empty());
}

#[test]
fn wildcards_do_not_replace_missing_hosts() {
    let (import, config) = import(
        "server { server_name *.example; location / { proxy_pass http://app; } }
         server { server_name admin.example; location / { auth_basic on; proxy_pass http://b; } }",
    );
    assert!(config.sites.is_empty(), "{}", import.text);
    assert!(
        import
            .text
            .contains("requests for \"admin.example\" would reach it")
    );
}
