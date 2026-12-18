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
    for line in [1, 3, 4, 8, 10, 11, 12, 13] {
        assert!(notes.contains(&format!(":{line}: ")), "{line}\n{notes}");
    }
    // X-Real-IP is the same in 3lisx.
    assert!(!notes.contains(":9: "), "{notes}");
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

/// As in the documentation of Authelia, with the login page as a fixed address.
const AUTHELIA: &str = r#"
    set $upstream_authelia http://127.0.0.1:9091/api/authz/auth-request;
    location /internal/authelia/authz {
        internal;
        proxy_pass $upstream_authelia;
        proxy_set_header X-Original-Method $request_method;
        proxy_set_header X-Original-URL $scheme://$http_host$request_uri;
        proxy_set_header X-Forwarded-For $remote_addr;
        proxy_set_header Content-Length "";
        proxy_set_header Connection "";
        proxy_pass_request_body off;
        proxy_next_upstream error timeout invalid_header http_500 http_502 http_503;
        proxy_redirect http:// $scheme://;
        proxy_http_version 1.1;
        proxy_cache_bypass $cookie_session;
        proxy_buffers 4 32k;
        send_timeout 5m;
    }"#;

const ASK: &str = r#"
    auth_request /internal/authelia/authz;
    auth_request_set $user $upstream_http_remote_user;
    auth_request_set $groups $upstream_http_remote_groups;
    proxy_set_header Remote-User $user;
    proxy_set_header Remote-Groups $groups;
    set_escape_uri $target_url $scheme://$http_host$request_uri;
    error_page 401 =302 https://auth.a.example/?rd=$target_url;"#;

fn with_login(authelia: &str, locations: &str) -> (Import, Config) {
    import(&format!(
        "server {{ listen 443 ssl; server_name a.example;
         ssl_certificate /c.pem; ssl_certificate_key /k.pem; {authelia} {locations} }}"
    ))
}

#[test]
fn auth_request_becomes_a_login() {
    let locations = format!(
        "root /srv;
         location ^~ /besucher/ {{ {ASK} try_files $uri $uri/ =404; }}
         location ^~ /api/visits/ {{ {ASK} proxy_pass http://127.0.0.1:8099; \
                                    proxy_set_header Host $host; }}"
    );
    let (import, config) = with_login(AUTHELIA, &locations);
    assert_eq!(import.active_sites, 1, "{}", import.text);
    let [login] = &config.logins[..] else {
        panic!("{}", import.text)
    };
    assert_eq!(login.path, "/api/authz/auth-request");
    assert_eq!(login.headers, ["Remote-Groups", "Remote-User"]);
    let page = "https://auth.a.example/?rd={url}";
    assert_eq!(login.redirect.as_deref(), Some(page));
    let mut upstreams = config.upstreams.iter();
    let upstream = upstreams.find(|u| u.name == login.upstream).unwrap();
    assert_eq!(upstream.servers, ["http://127.0.0.1:9091"]);

    let site = &config.sites[0];
    let routes = site.routes.iter();
    let routes = routes.map(|route| (route.path.as_str(), site.login_of(route)));
    let login = Some(login.name.as_str());
    let expected = [("/besucher/", login), ("/api/visits/", login), ("/", None)];
    assert_eq!(routes.collect::<Vec<_>>(), expected);
}

#[test]
fn login_of_a_server_counts_for_its_locations() {
    let locations = format!(
        "{ASK} location / {{ proxy_pass http://app; proxy_set_header Remote-User $user; }}
         location /public/ {{ auth_request off; proxy_pass http://app; \
                              proxy_set_header Host $host; }}"
    );
    let (import, config) = with_login(AUTHELIA, &locations);
    assert_eq!(import.active_sites, 1, "{}", import.text);
    let site = &config.sites[0];
    let is_protected = site.routes.iter().map(|r| site.login_of(r).is_some());
    assert_eq!(is_protected.collect::<Vec<_>>(), [true, false]);
    assert_eq!(config.logins[0].headers, ["Remote-User"]);
}

/// Authelia sends the address of its page in the answer, which 3lisx does not pass on.
#[test]
fn unknown_login_page_has_to_be_added() {
    let ask = ASK.replace(
        "https://auth.a.example/?rd=$target_url",
        "$redirection_url; auth_request_set $redirection_url $upstream_http_location",
    );
    let location = format!("location / {{ {ask} proxy_pass http://app; }}");
    let (import, config) = with_login(AUTHELIA, &location);
    assert!(config.sites.is_empty() && config.logins.is_empty());
    assert_eq!(import.inactive_sites, 1);

    // It is complete as soon as somebody adds the page.
    let text = import.text.replace(
        "# path = \"/api/authz/auth-request\"",
        "path = \"/api/authz/auth-request\"\nredirect = \"https://auth.a.example/\"",
    );
    let is_setting = |line: &&str| line.starts_with("# [") || line.contains(" = ");
    let lines = text.lines().skip(1).filter(is_setting);
    let lines: Vec<_> = lines.map(|line| line.trim_start_matches("# ")).collect();
    let config = parse(&lines.join("\n")).unwrap();
    assert_eq!(validate(&config), [], "{}", import.text);
    assert!(config.sites[0].routes[0].login.is_some());
}

#[test]
fn logins_that_are_not_the_same_stay_commented_out() {
    let location = format!("location / {{ {ASK} proxy_pass http://app; }}");
    let active = |authelia: &str, location: &str| with_login(authelia, location).0.active_sites;
    assert_eq!(active(AUTHELIA, &location), 1);

    let open = "location / { proxy_pass http://app; }";
    let protected = format!("location /admin/ {{ {ASK} proxy_pass http://app; }} {open}");
    assert_eq!(active(AUTHELIA, &protected), 1);
    for (from, to) in [
        ("$request_method;", "GET;"),
        ("$request_uri;", "/;"),
        ("internal;", "internal; proxy_set_header Cookie \"\";"),
        ("internal;", "internal; proxy_set_header X-Key secret;"),
        ("internal;", "internal; proxy_pass_request_headers off;"),
        ("internal;", "internal; proxy_method POST;"),
        ("internal;", "internal; if ($http_x) { return 200; }"),
        ("internal;", "internal; return 204;"),
        ("internal;", "internal; allow 10.0.0.0/8; deny all;"),
        ("internal;", "internal; some_unknown_setting;"),
        ("proxy_pass $upstream_authelia;", ""),
        ("http://127.0.0.1:9091/", "http://$auth_host/"),
        ("/internal/authelia/authz {", "~ ^/internal/ {"),
        ("set $up", "set $upstream_authelia http://other; set $up"),
    ] {
        assert!(AUTHELIA.contains(from), "{from}");
        let authelia = AUTHELIA.replacen(from, to, 1);
        assert_eq!(active(&authelia, &protected), 0, "{to}");
    }
    for (from, to) in [
        ("/internal/authelia/authz;", "/unknown;"),
        ("/internal/authelia/authz;", "$uri;"),
        ("Remote-User $user", "X-User $user"),
        ("Remote-User $user", "Remote-User $remote_user"),
        ("Remote-User $user", "Remote-User \"\""),
        ("401 =302", "401 =200"),
        ("401 =302", "401 403 =302"),
        ("401 =302", "403 401 =302"),
        ("https://auth.a.example/?rd=$target_url", "/login"),
        ("https://auth.a.example/?rd=$target_url", "@login"),
        ("https://auth.a.example/", "http://auth.a.example/"),
        ("https://auth.a.example/", "https://$host/"),
        ("$target_url;", "$other;"),
        ("auth_request /", "auth_basic x; auth_request /"),
        ("auth_request /", "satisfy any; deny all; auth_request /"),
    ] {
        assert!(ASK.contains(from), "{from}");
        let protected = protected.replacen(ASK, &ASK.replacen(from, to, 1), 1);
        assert_eq!(active(AUTHELIA, &protected), 0, "{to}");
    }

    // The cookie could be read, the name could be forged.
    let (import, _) = import(&format!(
        "server {{ listen 80; listen 443 ssl; server_name a.example;
         ssl_certificate /c.pem; ssl_certificate_key /k.pem; {AUTHELIA} {location} }}"
    ));
    assert_eq!(import.active_sites, 0);
    let headers = "auth_request_set $user $upstream_http_remote_user;
        proxy_set_header Remote-User $user;";
    let without_question = format!("location / {{ {headers} proxy_pass http://app; }}");
    assert_eq!(active(AUTHELIA, &without_question), 0);

    // NGINX also protects "/admin.php" here, but nothing below "/health" is open.
    let without_slash = protected.replace("/admin/", "/admin");
    assert_eq!(active(AUTHELIA, &without_slash), 0);
    let exact = format!("{location} location = /health {{ proxy_pass http://app; }}");
    assert_eq!(active(AUTHELIA, &exact), 0);
    let both = format!("{location} location /admin {{ {ASK} proxy_pass http://other; }}");
    assert_eq!(active(AUTHELIA, &both), 1);

    // Files that are open in NGINX and protected here, or the other way round.
    let pattern = format!("{location} location ~ \\.css$ {{ proxy_pass http://app; }}");
    assert_eq!(active(AUTHELIA, &pattern), 0);
    let pattern = format!("{open} location ~ ^/admin {{ {ASK} proxy_pass http://app; }}");
    assert_eq!(active(AUTHELIA, &pattern), 0);
}

/// All logs of the result as `format file hosts`, also those that are commented out.
fn logs(text: &str) -> Vec<String> {
    let text = text
        .replace("# ", "")
        .replace("This site is not active", "");
    let text: String = text
        .lines()
        .skip_while(|line| *line != "[[log]]")
        .collect::<Vec<_>>()
        .join("\n");
    let end = text.find("[[listener]]").unwrap_or(text.len());
    let logs = format!("version = 1\n{}", &text[..end]);
    let logs = parse(&logs).unwrap().logs.into_iter();
    logs.map(|log| {
        let file = log.file.unwrap_or("-".into());
        format!("{:?} {file} {}", log.format, log.hosts.join(","))
    })
    .collect()
}

#[test]
fn logs_keep_their_names_and_sites() {
    const A: &str = "server { server_name a; root /a; }";
    let case = |config: &str| {
        let (import, _) = import(config);
        assert_eq!(import.inactive_sites, 0, "{}", import.text);
        logs(&import.text)
    };
    let access = "Combined /var/log/3lisx/access.log ";
    assert!(case(A).is_empty());
    assert!(case(&format!("access_log off; {A}")).is_empty());
    assert_eq!(
        case(&format!("access_log /var/log/nginx/access.log; {A}")),
        [access]
    );
    assert_eq!(
        case(&format!(
            "log_format main '$remote_addr - $remote_user [$time_local] \"$request\" ' \
             '$status $body_bytes_sent \"$http_referer\" ' \
             '\"$http_user_agent\" \"$http_x_forwarded_for\"'; \
             access_log logs/access.log main buffer=32k flush=1m; {A}"
        )),
        [access]
    );
    // As on 3lis.de: one log for all and one of its own.
    assert_eq!(
        case(&format!(
            "access_log /var/log/nginx/access.log; error_log /var/log/nginx/error.log; {A}
             server {{ server_name b c; root /b; access_log /var/log/nginx/access.log;
                      access_log /var/log/nginx/b.access.log; }}"
        )),
        [
            access,
            "Errors /var/log/3lisx/error.log ",
            "Combined /var/log/3lisx/b.access.log b,c"
        ]
    );
    // NGINX writes its usual log for a, because only b has another one.
    assert_eq!(
        case(&format!(
            "{A} server {{ server_name b; root /b; access_log /srv/access.log; }}"
        )),
        [
            "Combined /var/log/3lisx/access.log a",
            "Combined /var/log/3lisx/access-2.log b"
        ]
    );
    assert_eq!(
        case(&format!("error_log /var/log/nginx/error.log warn; {A}")),
        ["Errors /var/log/3lisx/error.log ", "Json - "]
    );
    assert_eq!(
        case(&format!("access_log /dev/stdout; {A}")),
        ["Combined - "]
    );
}

#[test]
fn sites_with_other_logs_are_commented_out() {
    for log in [
        "access_log /var/log/a.log json;",
        "access_log syslog:server=192.0.2.1;",
        "access_log /var/log/$host.log;",
        "access_log /var/log/a.log.gz combined gzip=5;",
        "error_log syslog:server=192.0.2.1;",
    ] {
        assert!(is_commented_out(&format!("{log} root /srv;")), "{log}");
    }
    let other = "location / { root /a; } location /b/ { access_log /b.log; root /a; }";
    assert!(is_commented_out(other));
    let off = "location / { root /a; } location /b/ { access_log off; root /b; }";
    assert_eq!(routes(off).len(), 2);
}

#[test]
fn nobody_loses_the_usual_log_without_a_note() {
    let (import, _) = import("server { server_name a; root /a; }");
    assert!(notes(&import).contains("access.log without being told"));
}
