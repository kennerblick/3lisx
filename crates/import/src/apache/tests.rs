use std::path::Path;

use elisx_config::{Config, Route, Severity, parse, validate};

use super::{convert, import_text};
use crate::{Import, disk::Disk};

/// What exists in the tests.
const FILES: [&str; 11] = [
    "/srv/",
    "/srv/index.html",
    "/srv/data/",
    "/srv/data/a.txt",
    "/srv/data/old.bak",
    "/srv/data/.git/",
    "/srv/data/.git/config",
    "/other/",
    "/other/data/",
    "/other/data/b.txt",
    "/empty/",
];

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
    (import, config)
}

fn import_with(text: &str, files: &[&str]) -> (Import, Config) {
    check(import_text(text, files).unwrap())
}

fn import(text: &str) -> (Import, Config) {
    import_with(text, &FILES)
}

fn notes(import: &Import) -> String {
    let notes = import.notes.iter();
    notes.map(|note| format!("{note}\n")).collect()
}

/// A virtual host for HTTP with this content.
fn host(content: &str) -> String {
    format!("Listen 80\n<VirtualHost *:80>\nServerName a.example\n{content}\n</VirtualHost>")
}

fn describe(config: &Config) -> Vec<String> {
    let routes = config.sites.iter().flat_map(|site| &site.routes);
    let describe = |route: &Route| {
        let targets = [&route.upstream, &route.root, &route.redirect];
        let target = targets.into_iter().flatten().next().unwrap();
        format!("{} {target}", route.path)
    };
    routes.map(describe).collect()
}

/// The routes of a site as `path target`. Empty if it is not active.
fn routes(content: &str) -> Vec<String> {
    describe(&import(&host(content)).1)
}

/// Every active site as `hosts listeners`.
fn sites(text: &str) -> Vec<String> {
    let (_, config) = import(text);
    let sites = config.sites.iter();
    let names = sites.map(|s| format!("{} {}", s.hosts.join("+"), s.listeners.join("+")));
    names.collect()
}

#[test]
fn apache_answers_in_its_own_order() {
    let content = "DocumentRoot /srv
        Alias /data /other/data
        Redirect /old https://b.example/old
        ProxyPass /api/v1 http://one:1/api/v1
        ProxyPass /api http://two/api";
    assert_eq!(
        routes(content),
        [
            "/ /srv",
            "/api two-80",
            "/api/v1 one-1",
            "/data /other",
            "/old https://b.example{uri}",
        ]
    );
    // A backend for everything comes first, also if something else is more exact.
    let content = "Redirect /old https://b.example/old
        ProxyPass /data !
        ProxyPass / http://app:1/
        DocumentRoot /srv";
    assert_eq!(routes(content), ["/ app-1", "/data /srv"]);
    let content = "<Location /a>\nProxyPass http://one:1/a\n</Location>
        ProxyPass / http://two:2/";
    assert_eq!(routes(content), ["/ two-2", "/a one-1"]);
    // Nothing can answer the exception, so it must not reach the backend.
    assert!(routes("ProxyPass /a !\nProxyPass / http://app:1/").is_empty());
}

#[test]
fn what_is_protected_never_becomes_active() {
    let refused = [
        "Require valid-user",
        "Require all denied",
        "Require ip 192.0.2.0/24",
        "Order deny,allow\nDeny from all",
        "<Limit GET>\nRequire user me\n</Limit>",
        "<RequireAll>\nRequire all granted\nRequire not ip 192.0.2.1\n</RequireAll>",
        "<If \"true\">\nRequire all denied\n</If>",
        "SSLRequireSSL",
        "SSLVerifyClient require",
        "SetHandler some-program",
        "SomethingNew on",
    ];
    for protection in refused {
        for section in [
            "Location /data",
            "Location ~ ^/data/",
            "LocationMatch [a-z]",
        ] {
            let name = section.split(' ').next().unwrap();
            let content = format!("<{section}>\n{protection}\n</{name}>\nDocumentRoot /srv");
            let (import, config) = import(&host(&content));
            assert!(config.sites.is_empty(), "{content}");
            assert_eq!(import.inactive_sites, 1, "{content}");
            assert!(import.text.contains("# - apache2.conf:"), "{}", import.text);
        }
        for section in [
            "Directory /srv/data",
            "Directory /srv/d*",
            "DirectoryMatch ^/srv/data$",
            "Directory ${UNKNOWN}",
            "Files a.txt",
            "Files *.bak",
            "FilesMatch \\.(bak|old)$",
        ] {
            let name = section.split(' ').next().unwrap();
            let content = format!("<{section}>\n{protection}\n</{name}>\nDocumentRoot /srv");
            assert!(routes(&content).is_empty(), "{content}");
            // Sections for files do not count for backends.
            let content = format!("<{section}>\n{protection}\n</{name}>\nProxyPass / http://a:1/");
            assert_eq!(routes(&content), ["/ a-1"], "{content}");
        }
        for pattern in ["*", "http://a:1/"] {
            let content =
                format!("<Proxy {pattern}>\n{protection}\n</Proxy>\nProxyPass / http://a:1/");
            let is_for_visitors = protection == "SSLRequireSSL";
            assert_eq!(routes(&content).is_empty(), !is_for_visitors, "{content}");
        }
    }
}

#[test]
fn open_directories_stay_open() {
    for access in [
        "<Directory />\nRequire all denied\n</Directory>
         <Directory /srv>\nRequire all granted\n</Directory>",
        "<Directory /srv>\nOrder allow,deny\nAllow from all\n</Directory>",
        "<FilesMatch ^\\.ht>\nRequire all denied\n</FilesMatch>",
        "<DirectoryMatch /\\.git>\nRequire all denied\n</DirectoryMatch>",
        "<Files *.sql>\nRequire all denied\n</Files>",
        "<Directory /elsewhere>\nRequire valid-user\n</Directory>",
        "<Directory /srv//>\nRequire all granted\n</Directory>",
        "<Location /server-status>\nSetHandler server-status\nRequire local\n</Location>",
    ] {
        assert_eq!(
            routes(&format!("{access}\nDocumentRoot /srv")),
            ["/ /srv"],
            "{access}"
        );
    }
    // The shorter path comes first, wherever it is.
    let content = "<Directory /srv/data>\nRequire all granted\n</Directory>
        <Directory /srv>\nRequire all denied\n</Directory>\nAlias /data /srv/data";
    assert_eq!(routes(content), ["/data /srv"]);
    // The backend could have such a page, too, and nobody must reach it.
    let status = "<Location /server-status>\nSetHandler server-status\nRequire local\n</Location>";
    let content = format!("{status}\nProxyPass / http://a:1/");
    let expected = ["/ a-1", "/server-status http://{host}/"];
    assert_eq!(routes(&content), expected);
    // It redirects before it asks for a password.
    let content = format!("{status}\nRedirect / https://a.example/");
    assert_eq!(routes(&content), ["/ https://a.example{uri}"]);
}

#[test]
fn files_for_overrides_are_found() {
    let allowed = "<Directory /srv>\nAllowOverride All\n</Directory>\nDocumentRoot /srv";
    for (file, is_active) in [
        ("/srv/data/.htaccess", false),
        ("/srv/.htaccess", false),
        ("/srv/.hidden/.htaccess", true),
        ("/.htaccess", true),
        ("/other/.htaccess", true),
    ] {
        let files = [&FILES[..], &["/srv/.hidden/", file]].concat();
        let (import, config) = import_with(&host(allowed), &files);
        assert_eq!(config.sites.len(), usize::from(is_active), "{file}");
        let note = format!("{file}:1: .htaccess: Apache also follows this file");
        assert_eq!(notes(&import).contains(&note), !is_active, "{file}");
        let forbidden = allowed.replace(" All", " None");
        assert_eq!(import_with(&host(&forbidden), &files).1.sites.len(), 1);
    }
    let content = format!("AccessFileName rules\n{allowed}");
    let files = [&FILES[..], &["/srv/data/rules"]].concat();
    assert!(import_with(&host(&content), &files).1.sites.is_empty());
    // Files above the website count, too.
    let content = "<Directory />\nAllowOverride All\n</Directory>\nDocumentRoot /srv/data";
    let files = [&FILES[..], &["/srv/.htaccess"]].concat();
    assert!(import_with(&host(content), &files).1.sites.is_empty());
}

#[test]
fn programs_are_not_shown() {
    let import = |content: &str, file: &str| {
        let files = [&FILES[..], &[file]].concat();
        let (import, config) = import_with(&host(content), &files);
        assert!(notes(&import).contains("does not translate this") || !config.sites.is_empty());
        config.sites.len()
    };
    assert_eq!(import("DocumentRoot /srv", "/srv/data/a.PHP"), 0);
    assert_eq!(import("DocumentRoot /srv", "/srv/a.php.txt"), 0);
    assert_eq!(import("DocumentRoot /srv", "/srv/a.py"), 1);
    let handler = "AddHandler cgi-script .cgi .py\nDocumentRoot /srv";
    assert_eq!(import(handler, "/srv/a.py"), 0);
    let section = "<Directory /srv>\nAddHandler cgi-script py\n</Directory>\nDocumentRoot /srv";
    assert_eq!(import(section, "/srv/a.py"), 0);

    let cgi = "DocumentRoot /srv\nScriptAlias /cgi-bin/";
    assert_eq!(import(&format!("{cgi} /empty/"), "/srv/b"), 1);
    assert_eq!(import(&format!("{cgi} /other/data/"), "/srv/a.php"), 0);
    assert!(routes(&format!("{cgi} /other/data/")).is_empty());
    assert!(routes("DocumentRoot /srv\nSetHandler application/x-httpd-php").is_empty());
    assert!(routes("DocumentRoot /missing").is_empty());
    assert!(routes("DocumentRoot /other/../srv").is_empty());
    assert_eq!(routes("DocumentRoot /srv//./"), ["/ /srv"]);
    assert!(routes("DocumentRoot /srv\nWSGIScriptAlias /app /app.wsgi").is_empty());
}

#[test]
fn redirects_are_translated() {
    for (line, expected) in [
        ("Redirect / https://b.example/", "/ https://b.example{uri}"),
        (
            "Redirect permanent / https://b.example/c/",
            "/ https://b.example/c{uri}",
        ),
        (
            "Redirect 302 /a.html /b.html",
            "/a.html http://{host}/b.html",
        ),
        (
            "RedirectPermanent /a https://b.example/",
            "/a https://b.example/",
        ),
        (
            "RedirectMatch ^/(.*)$ https://b.example/$1",
            "/ https://b.example{uri}",
        ),
        (
            "RedirectMatch 301 ^/a$ https://b.example/",
            "/a https://b.example/",
        ),
        (
            "<Location /a>\nRedirect https://b.example/\n</Location>",
            "/a https://b.example/",
        ),
        ("Redirect gone /a", ""),
        ("Redirect / https://b.example", ""),
        ("RedirectMatch ^/([a-z]+)$ https://b.example/$1", ""),
        ("RedirectMatch ^/a/(.*)$ https://b.example/$1", ""),
    ] {
        let routes = routes(line);
        let first = routes.first().map_or("", String::as_str);
        assert_eq!(first, expected, "{line}");
    }
}

#[test]
fn rules_are_translated_if_they_are_simple() {
    const TO_HTTPS: &str = "RewriteRule ^ https://%{HTTP_HOST}%{REQUEST_URI} [R=301,L]";
    let to_https = Some("/ https://{host}{uri}");
    for (rules, expected) in [
        (TO_HTTPS, to_https),
        (
            "RewriteRule ^(.*)$ https://%{SERVER_NAME}$1 [R,L]",
            to_https,
        ),
        (
            "RewriteRule ^/?(.*) https://%{SERVER_NAME}/$1 [END,NE,R=permanent]",
            to_https,
        ),
        ("RewriteRule ^/a$ /b [R]", Some("/a http://{host}/b")),
        (
            "RewriteRule ^ https://%{HTTP_HOST}%{REQUEST_URI}?a [R]",
            None,
        ),
        ("RewriteRule ^/(.*)$ /index.html?$1", None),
        ("RewriteRule ^/a - [F]", None),
        ("RewriteRule ^/(.*)$ http://app:1/$1 [P]", None),
        (
            "RewriteRule .* - [E=HTTP_AUTHORIZATION:%{HTTP:Authorization}]",
            Some("/ /srv"),
        ),
    ] {
        let routes = routes(&format!("RewriteEngine on\n{rules}\nDocumentRoot /srv"));
        let is_expected =
            expected.map_or(routes.is_empty(), |route| routes.contains(&route.into()));
        assert!(is_expected, "{rules}: {routes:?}");
    }
    for (conditions, expected) in [
        ("RewriteCond %{HTTPS} off", to_https),
        ("RewriteCond %{HTTPS} !=on", to_https),
        ("RewriteCond %{SERVER_PORT} !^443$", to_https),
        ("RewriteCond %{HTTPS} on", Some("/ /srv")),
        ("RewriteCond %{SERVER_NAME} =a.example", to_https),
        (
            "RewriteCond %{SERVER_NAME} =b [OR]\nRewriteCond %{SERVER_NAME} =a.example",
            to_https,
        ),
        (
            "RewriteCond %{HTTPS} off\nRewriteCond %{HTTP_HOST} ^www\\.",
            Some("/ /srv"),
        ),
        (
            "RewriteCond %{REQUEST_URI} !^/\\.well-known/acme-challenge/",
            to_https,
        ),
        ("RewriteCond %{REMOTE_ADDR} !^192", None),
        (
            "RewriteCond %{HTTPS} off [OR]\nRewriteCond %{REMOTE_ADDR} x",
            to_https,
        ),
        (
            "RewriteCond %{HTTPS} on [OR]\nRewriteCond %{REMOTE_ADDR} x",
            None,
        ),
        ("RewriteCond %{HTTP_HOST} (?=a)", None),
    ] {
        let content = format!("RewriteEngine on\n{conditions}\n{TO_HTTPS}\nDocumentRoot /srv");
        let routes = routes(&content);
        assert_eq!(routes.first().map(String::as_str), expected, "{conditions}");
    }
    let without_www = "ServerAlias www.b.example
        RewriteEngine on
        RewriteCond %{HTTP_HOST} ^www\\.(.+)$ [NC]
        RewriteRule ^ https://%1%{REQUEST_URI} [R=301,L]
        RewriteRule ^ https://%{HTTP_HOST}%{REQUEST_URI} [R=301,L]";
    let expected = ["/ https://{host}{uri}", "/ https://b.example{uri}"];
    assert_eq!(routes(without_www), expected);
    let socket = "RewriteEngine on
        RewriteCond %{HTTP:Upgrade} =websocket [NC]
        RewriteRule /(.*) ws://app:1/$1 [P,L]
        ProxyPass / http://app:1/";
    assert_eq!(routes(socket), ["/ app-1"]);
    // Without the engine, nothing happens.
    assert_eq!(
        routes(&format!("{TO_HTTPS}\nDocumentRoot /srv")),
        ["/ /srv"]
    );
    let single = "<Directory /srv>\nRewriteEngine on
        RewriteCond %{REQUEST_FILENAME} !-f
        RewriteRule ^ index.html [L]\n</Directory>\nDocumentRoot /srv";
    assert_eq!(routes(single), ["/ /srv"]);
    assert!(routes(&single.replace("!-f", "!-f [OR]")).is_empty());
}

#[test]
fn backends_need_fixed_addresses() {
    let balancer = "<Proxy balancer://c>\nBalancerMember http://b:1 route=1
        BalancerMember http://a:1\nProxySet lbmethod=byrequests\n</Proxy>
        ProxyPass / balancer://c/";
    for (lines, expected) in [
        ("ProxyPass / http://app/", Some("http://app:80")),
        ("ProxyPass / https://app/ retry=0", Some("https://app:443")),
        ("ProxyPass /ws ws://app:1/ws", Some("http://app:1")),
        (balancer, Some("http://a:1 http://b:1")),
        ("ProxyPass / balancer://unknown/", None),
        ("ProxyPass /a http://app/b", None),
        ("ProxyPass / ajp://app:8009/", None),
        ("ProxyPass / unix:/run/app|http://app/", None),
        ("ProxyPass / http://app/ something=new", None),
        ("ProxyPassMatch ^/(.*)$ http://app/$1", None),
        (
            "RequestHeader set X-User admin\nProxyPass / http://app/",
            None,
        ),
        (
            "RequestHeader set X-Forwarded-Proto https\nProxyPass / http://app/",
            Some("http://app:80"),
        ),
        (
            "RequestHeader unset Proxy early\nProxyPass / http://app/",
            Some("http://app:80"),
        ),
    ] {
        let (_, config) = import(&host(lines));
        let servers = config.upstreams.first().map(|u| u.servers.join(" "));
        assert_eq!(servers.as_deref(), expected, "{lines}");
    }
    assert!(routes(&balancer.replace("route=1", "status=+D")).is_empty());
}

#[test]
fn the_first_fitting_host_counts() {
    let server = |names: &str, target: &str| {
        format!(
            "<VirtualHost *:80>\nServerAlias {names}\nRedirect / http://{target}/\n</VirtualHost>\n"
        )
    };
    let import = |servers: &[String]| {
        let (import, config) = import(&format!("Listen 80\n{}", servers.concat()));
        let sites = config.sites.iter();
        let targets =
            sites.map(|s| format!("{} {}", s.hosts.join("+"), describe(&config_of(s))[0]));
        (import, targets.collect::<Vec<_>>())
    };
    let (_, found) = import(&[server("a.x *.a.x", "one"), server("a.x b.a.x c.x", "two")]);
    assert_eq!(
        found,
        ["*.a.x+a.x / http://one{uri}", "c.x / http://two{uri}"],
    );
    // The name belongs to a pattern that 3lisx does not know, so nothing else may answer.
    let (import_, found) = import(&[server("ad*.a.x", "one"), server("admin.a.x *.a.x", "two")]);
    assert!(found.is_empty(), "{}", import_.text);
    let (_, found) = import(&[server("*", "one"), server("b.a.x", "two")]);
    assert!(found.is_empty());
}

fn config_of(site: &elisx_config::Site) -> Config {
    let mut config = parse("version = 1").unwrap();
    config.sites = vec![site.clone()];
    config
}

#[test]
fn addresses_need_a_listener() {
    let server = |address: &str, inside: &str| {
        format!(
            "<VirtualHost {address}>\nServerName a.x\nRedirect / http://b/\n{inside}\n</VirtualHost>\n"
        )
    };
    let tls = "SSLEngine on\nSSLCertificateFile /a.pem\nSSLCertificateKeyFile a.key";
    for (listen, servers, expected) in [
        ("Listen 80", server("*:80", ""), vec!["a.x http"]),
        ("Listen 80", server("*", ""), vec!["a.x http"]),
        (
            "Listen 80",
            server("192.0.2.1:80", ""),
            vec!["a.x http-192.0.2.1"],
        ),
        (
            "Listen 192.0.2.1:80",
            server("*:80", ""),
            vec!["a.x http-192.0.2.1"],
        ),
        ("Listen 192.0.2.1:80", server("192.0.2.2:80", ""), vec![]),
        (
            "Listen 80\nListen [::]:80",
            server("*:80", ""),
            vec!["a.x http+http6"],
        ),
        ("Listen 80", server("*:81", ""), vec![]),
        ("Listen 80", server("name.example:80", ""), vec![]),
        (
            "Listen 443 https",
            server("_default_:443", tls),
            vec!["a.x https"],
        ),
        ("Listen 443", server("*:443", "SSLEngine optional"), vec![]),
        ("Listen 443", server("*:443", "SSLEngine on"), vec![]),
        (
            "Listen 80\nServerName a.x\nRedirect / http://b/",
            String::new(),
            vec!["a.x http"],
        ),
        (
            "ServerName b.x\nListen 80",
            server("*:80", "").replace("ServerName a.x\n", ""),
            vec!["b.x http"],
        ),
    ] {
        assert_eq!(
            sites(&format!("{listen}\n{servers}")),
            expected,
            "{listen}\n{servers}"
        );
    }
}

#[test]
fn certificates_come_from_files_or_an_authority() {
    let server = |inside: &str| {
        format!(
            "ServerRoot /etc/httpd\nListen 443\nMDomain a.x\n<VirtualHost *:443>\nServerName a.x
             SSLEngine on\nRedirect / http://b/\n{inside}\n</VirtualHost>\n"
        )
    };
    let (_, config) = import(&server(
        "SSLCertificateFile a.pem\nSSLCertificateKeyFile /a.key",
    ));
    let certificate = &config.certificates[0];
    assert_eq!(certificate.chain.as_deref(), Some("/etc/httpd/a.pem"));
    assert_eq!(certificate.key.as_deref(), Some("/a.key"));
    let (import_, config) = import(&server(""));
    assert!(config.certificates[0].acme);
    assert!(import_.text.contains("terms_of_service_agreed = false"));
    for inside in [
        "SSLCertificateFile a.pem",
        "SSLVerifyClient require",
        "ServerName b.x",
        "MDCertificateAuthority something",
    ] {
        assert!(import(&server(inside)).1.sites.is_empty(), "{inside}");
    }
}

#[test]
fn settings_count_for_a_whole_site() {
    let (import, config) = import(&host(
        "Header always set X-Frame-Options DENY
         Header unset Server
         Header set Set-Cookie a
         Header set X-Time %t
         Header append Vary Origin
         Header set X-Env 1 env=A
         LimitRequestBody 10485761
         ProxyPass / http://app:1/",
    ));
    let site = &config.sites[0];
    assert_eq!(site.max_body_mib, Some(11));
    assert_eq!(site.headers.len(), 2);
    assert_eq!(site.headers["X-Frame-Options"], "DENY");
    for line in 6..=10 {
        let part = format!("apache2.conf:{line}: ");
        assert!(notes(&import).contains(&part), "{part}\n{}", notes(&import));
    }
    for line in [
        "SecRuleEngine On",
        "Use something",
        "ServerPath /a",
        "SomethingNew 1",
    ] {
        assert!(
            routes(&format!("{line}\nDocumentRoot /srv")).is_empty(),
            "{line}"
        );
    }
    for line in [
        "SecRuleEngine DetectionOnly",
        "KeepAlive On",
        "UserDir disabled",
    ] {
        assert_eq!(
            routes(&format!("{line}\nDocumentRoot /srv")).len(),
            1,
            "{line}"
        );
    }
}

#[test]
fn conditions_are_decided_as_in_apache() {
    let used = |condition: &str, name: &str| {
        let content = format!(
            "LoadModule alias_module modules/mod_alias.so
             LoadModule php_module modules/libphp8.3.so
             Define KNOWN
             <IfModule nothing>\nDefine MENTIONED\n</IfModule>
             <{name} {condition}>\nAlias /data /other/data\n</{name}>
             {}",
            host("DocumentRoot /srv")
        );
        let (import, config) = import(&content);
        match import.active_sites {
            0 => None,
            _ => Some(describe(&config).len() == 2),
        }
    };
    for (name, condition, expected) in [
        ("IfModule", "alias_module", Some(true)),
        ("IfModule", "mod_alias.c", Some(true)),
        ("IfModule", "!mod_alias.c", Some(false)),
        ("IfModule", "mod_ssl.c", Some(false)),
        ("IfModule", "!mod_ssl.c", Some(true)),
        ("IfModule", "mod_php8.c", Some(true)),
        ("IfModule", "log_config_module", Some(true)),
        ("IfDefine", "KNOWN", Some(true)),
        ("IfDefine", "!KNOWN", Some(false)),
        ("IfDefine", "MENTIONED", Some(false)),
        ("IfDefine", "UNKNOWN", None),
        ("IfDefine", "!UNKNOWN", None),
        ("IfVersion", ">= 2.4", Some(true)),
        ("IfVersion", "< 2.4", Some(false)),
        ("IfVersion", "2.2", Some(false)),
        ("IfVersion", ">= 2.4.49", None),
        ("IfVersion", "~ ^2", None),
        ("IfFile", "/srv/index.html", Some(true)),
        ("IfFile", "/srv/missing", Some(false)),
    ] {
        assert_eq!(used(condition, name), expected, "{name} {condition}");
    }
}

#[test]
fn variables_are_inserted() {
    let text =
        host("Define directory /srv\nDocumentRoot ${directory}\nServerAlias ${NAME}.x ${NO}");
    let variables = |name: &str| (name == "NAME").then(|| "b".to_owned());
    let disk = Disk::Listed(&FILES);
    let import = convert("a", &text, Path::new("/"), &variables, disk).unwrap();
    let (import, config) = check(import);
    assert_eq!(config.sites[0].hosts, ["a.example", "b.x"]);
    assert!(
        notes(&import).contains("a:2: <virtualhost>: "),
        "{}",
        notes(&import)
    );
}

#[test]
fn mistakes_name_their_line() {
    let deep = "<Files a>\n".repeat(100);
    for (text, expected) in [
        ("\n<Files a>", "apache2.conf:2: <files> is not closed"),
        (
            "<Files a>\n</Directory>",
            "apache2.conf:2: there is no section <directory>",
        ),
        ("</Files>", "apache2.conf:1: there is no section <files>"),
        ("<Files a", "apache2.conf:1: the bracket"),
        (
            "Include other.conf",
            "apache2.conf:1: cannot read /etc/apache2/other.conf",
        ),
        (
            "Include ${DIRECTORY}/a",
            "apache2.conf:1: the variable DIRECTORY is not set",
        ),
        (&deep, "too many sections"),
    ] {
        let message = import_text(text, &[]).unwrap_err();
        assert!(message.contains(expected), "{message}");
    }
}

#[test]
fn the_profile_for_the_key_exchange_is_named() {
    let (import, _) = import(&host("SSLECCurve secp384r1\nProxyPass / http://app:1/"));
    let found = notes(&import).to_lowercase();
    assert!(found.contains("ssleccurve: tls_profile decides"), "{found}");
}
