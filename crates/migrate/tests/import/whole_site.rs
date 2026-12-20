//! The whole site 3lis.de: what the import makes of its NGINX configuration, and whether
//! `examples/3lis.de.toml`, the finished result, answers like NGINX.

use std::{
    collections::HashSet,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::Path,
    process::Command,
    thread::{sleep, spawn},
    time::Duration,
};

use crate::{
    common::{Running, create_certificate, free_port},
    nginx::{import, start_backend, start_named_backend, start_nginx},
    php::{FASTCGI_PHP, HONEYPOT, PARAMETERS, start_php},
};

const EXAMPLE: &str = include_str!("../../../../examples/3lis.de.toml");
const LOGIN_PAGE: &str = "https://auth.example.com/";
const ROOT: &str = "/var/www/lernseite";

const MAIN: &str = r#"
daemon off;
master_process off;
pid DIRECTORY/nginx.pid;
events { worker_connections 64; }
http {
    client_body_temp_path DIRECTORY/temp;
    proxy_temp_path DIRECTORY/temp;
    fastcgi_temp_path DIRECTORY/temp;
    uwsgi_temp_path DIRECTORY/temp;
    scgi_temp_path DIRECTORY/temp;
    types { text/html html; text/css css; text/javascript js; text/plain txt; }
    access_log DIRECTORY/nginx-access.log;
    limit_req_zone $binary_remote_addr zone=general:10m rate=20r/s;
    server {
        listen 127.0.0.1:HTTP;
        server_name 3lis.de;
        return 301 https://$host$request_uri;
    }
    server {
        listen 127.0.0.1:SECURE ssl http2;
        server_name 3lis.de;
        root DIRECTORY/www;
        index index.php index.html;
        ssl_certificate DIRECTORY/3lis.de;
        ssl_certificate_key DIRECTORY/3lis.de.private;
        ssl_protocols TLSv1.3;
        add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
        add_header X-Frame-Options DENY;
        add_header X-Content-Type-Options nosniff;
        add_header Content-Security-Policy "frame-ancestors 'none'; base-uri 'self'; object-src 'none'; form-action 'self'" always;
        limit_req zone=general burst=100 nodelay;
        include snippets/visitors.conf;
        include snippets/honeypot.conf;
        location / { try_files $uri $uri/ =404; }
        location /api/ { proxy_pass http://127.0.0.1:BACKEND; proxy_set_header Host $host; }
        location ^~ /portsentry/ {
            location ~ \.php$ {
                include snippets/fastcgi-php.conf;
                fastcgi_pass unix:DIRECTORY/php.sock;
            }
        }
    }
}
"#;

/// deploy/nginx-3lis-besucher.conf of attack-monitor, with other addresses.
const VISITORS: &str = r#"
access_log DIRECTORY/nginx-access.log;
access_log DIRECTORY/nginx-3lis.access.log;
include snippets/authelia-location.conf;
location ^~ /besucher/ {
    include snippets/authelia-authrequest.conf;
    try_files $uri $uri/ =404;
}
location ^~ /api/visits {
    include snippets/authelia-authrequest.conf;
    proxy_pass http://127.0.0.1:BACKEND;
    proxy_set_header Host $host;
}
location ~* \.(?:js|mjs|css)$ {
    add_header Cache-Control "no-cache";
    add_header Strict-Transport-Security "max-age=63072000; includeSubDomains" always;
    add_header X-Frame-Options DENY;
    add_header X-Content-Type-Options nosniff;
    add_header Content-Security-Policy "frame-ancestors 'none'; base-uri 'self'; object-src 'none'; form-action 'self'" always;
    try_files $uri =404;
}
"#;

/// From the documentation of Authelia.
const LOGIN_LOCATION: &str = r#"
location /internal/authelia/authz {
    internal;
    proxy_pass http://127.0.0.1:LOGIN/api/authz/auth-request;
    proxy_set_header X-Original-Method $request_method;
    proxy_set_header X-Original-URL $scheme://$http_host$request_uri;
    proxy_set_header X-Forwarded-For $remote_addr;
    proxy_set_header Content-Length "";
    proxy_set_header Connection "";
    proxy_pass_request_body off;
}
"#;
const LOGIN_REQUEST: &str = r"
auth_request /internal/authelia/authz;
auth_request_set $user $upstream_http_remote_user;
proxy_set_header Remote-User $user;
auth_request_set $redirection_url $upstream_http_location;
error_page 401 =302 $redirection_url;
";

/// Paths, whether the visitor is logged in, and a part of the answer.
const SAME: [(&str, bool, &str); 20] = [
    ("/", false, "200 start"),
    ("/assets/app.js", false, "200 script"),
    ("/assets/app.css", false, "200 style"),
    ("/missing", false, "404"),
    ("/api/feed?since=1", false, "200 /api/feed?since=1 3lis.de"),
    ("/api/visits", false, "302 https://auth.example.com/"),
    ("/api/visits?days=7", false, "302 https://auth.example.com/"),
    ("/api/visits/more", false, "302 https://auth.example.com/"),
    ("/api/visits?days=7", true, "200 /api/visits?days=7 3lis.de"),
    ("/besucher/", false, "302 https://auth.example.com/"),
    ("/besucher/app.js", false, "302 https://auth.example.com/"),
    ("/besucher/missing", false, "302 https://auth.example.com/"),
    ("/besucher/", true, "200 statistics"),
    ("/besucher/app.js", true, "200 internal"),
    ("/lernen/", false, "200 PHP /lernen/index.php"),
    (
        "/lernen/index.php?a=b",
        false,
        "200 PHP /lernen/index.php a=b",
    ),
    (
        "/lernen/other.php",
        false,
        "200 honeypot /lernen/other.php 3lis.de",
    ),
    ("/wp-login.php", false, "200 honeypot /wp-login.php 3lis.de"),
    ("/api/x.php", false, "200 honeypot /api/x.php 3lis.de"),
    (
        "/portsentry/list.php?q=1",
        false,
        "200 PHP /portsentry/list.php q=1",
    ),
];

/// Reasons that the import has to write above the site.
const REASONS: [&str; 2] = [
    r#"NGINX also protects "/api/visitsx", which would reach "/api/""#,
    r#"Write its address in "redirect" of the [[login]]"#,
];

struct Site {
    http: u16,
    https: u16,
    api: u16,
    honeypot: u16,
    login: u16,
}

impl Site {
    fn write_nginx(&self, directory: &Path) {
        create_certificate(directory, "3lis.de");
        for (name, content) in [
            ("nginx/nginx.conf", MAIN),
            ("nginx/fastcgi_params", PARAMETERS),
            ("nginx/snippets/fastcgi-php.conf", FASTCGI_PHP),
            (
                "nginx/snippets/honeypot.conf",
                &HONEYPOT.replace("BACKEND", &self.honeypot.to_string()),
            ),
            ("nginx/snippets/visitors.conf", VISITORS),
            ("nginx/snippets/authelia-location.conf", LOGIN_LOCATION),
            ("nginx/snippets/authelia-authrequest.conf", LOGIN_REQUEST),
            ("www/index.html", "start"),
            ("www/assets/app.js", "script"),
            ("www/assets/app.css", "style"),
            ("www/besucher/index.html", "statistics"),
            ("www/besucher/app.js", "internal"),
            ("www/lernen/index.php", "source"),
            ("www/lernen/other.php", "source"),
            ("www/portsentry/list.php", "source"),
        ] {
            let path = directory.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let content = content
                .replace("DIRECTORY", &directory.display().to_string())
                .replace("BACKEND", &self.api.to_string())
                .replace(":LOGIN", &format!(":{}", self.login))
                .replace(":SECURE", &format!(":{}", self.https))
                .replace(":HTTP", &format!(":{}", self.http));
            fs::write(path, content).unwrap();
        }
    }

    /// The example with the addresses and directories of this test.
    fn example(&self, directory: &Path) -> String {
        let directory = directory.display();
        let mut text = EXAMPLE.to_owned();
        for (from, to) in [
            ("0.0.0.0:80", format!("127.0.0.1:{}", self.http)),
            ("0.0.0.0:443", format!("127.0.0.1:{}", self.https)),
            ("127.0.0.1:8099", format!("127.0.0.1:{}", self.api)),
            ("127.0.0.1:8098", format!("127.0.0.1:{}", self.honeypot)),
            ("127.0.0.1:9091", format!("127.0.0.1:{}", self.login)),
            (
                "/var/run/php/php8.4-fpm.sock",
                format!("{directory}/php.sock"),
            ),
            (ROOT, format!("{directory}/www")),
            ("/var/log/3lisx", format!("{directory}")),
            (
                "/etc/3lisx/certs/3lis.de/chain.pem",
                format!("{directory}/3lis.de"),
            ),
            (
                "/etc/3lisx/certs/3lis.de/key.pem",
                format!("{directory}/3lis.de.private"),
            ),
        ] {
            assert!(text.contains(from), "{from}");
            text = text.replace(from, &to);
        }
        text
    }

    /// Status and target of a redirect or content, then the headers for browsers.
    fn ask(&self, directory: &Path, path: &str, logged_in: bool) -> String {
        let cookie = if logged_in {
            "session=yes"
        } else {
            "session=no"
        };
        let format = "\n%{http_code} %{redirect_url}\n%header{strict-transport-security} \
            %header{content-security-policy}";
        let output = Command::new("curl")
            .args(["--silent", "--noproxy", "*", "--max-time", "10"])
            .args(["--write-out", format, "--cookie", cookie])
            .arg("--cacert")
            .arg(directory.join("3lis.de"))
            .args(["--resolve", &format!("3lis.de:{}:127.0.0.1", self.https)])
            .arg(format!("https://3lis.de:{}{path}", self.https))
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let mut parts = text.rsplitn(3, '\n');
        let (headers, answer, content) = (
            parts.next().unwrap(),
            parts.next().unwrap(),
            parts.next().unwrap(),
        );
        // The backend gets more headers from 3lisx, and the port in `Host`.
        let content = content
            .split_inclusive("3lis.de")
            .next()
            .unwrap_or_default();
        match answer.split_once(' ').unwrap() {
            ("200", _) => format!("200 {content}\n{headers}"),
            // 3lisx adds the address that the visitor wanted to see.
            (_, target) if target.starts_with(LOGIN_PAGE) => format!("302 {LOGIN_PAGE}\n{headers}"),
            (status, target) => format!("{status} {target}\n{headers}"),
        }
    }

    fn ask_all(&self, directory: &Path) -> Vec<String> {
        let answers = SAME.iter();
        answers
            .map(|(path, logged_in, _)| self.ask(directory, path, *logged_in))
            .collect()
    }
}

/// Answers like Authelia: only visitors with the right cookie are logged in.
fn start_login() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    spawn(move || {
        for connection in listener.incoming() {
            spawn(move || judge(&connection.unwrap()));
        }
    });
    port
}

fn judge(mut connection: &TcpStream) {
    let lines = BufReader::new(connection).lines();
    let mut head = lines
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty());
    let answer = if head.any(|line| line.ends_with("session=yes")) {
        "200 OK\r\nRemote-User: somebody"
    } else {
        "401 Unauthorized\r\nLocation: https://auth.example.com/?rd=somewhere"
    };
    let _ = write!(
        connection,
        "HTTP/1.1 {answer}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
}

#[test]
fn example_of_3lis_de_answers_like_nginx() {
    let site = Site {
        http: free_port(),
        https: free_port(),
        api: start_backend(),
        honeypot: start_named_backend("honeypot "),
        login: start_login(),
    };
    let mut expected = Vec::new();
    let server = Running::start("import-site", |directory| {
        site.write_nginx(directory);
        start_php(directory);
        let mut nginx = start_nginx(directory, site.https);
        expected = site.ask_all(directory);
        nginx.kill().unwrap();
        nginx.wait().unwrap();
        let output = import("nginx", &[directory.join("nginx/nginx.conf")]);
        check_import(&String::from_utf8(output.stdout).unwrap());
        site.example(directory)
    });

    let answers = site.ask_all(&server.directory);
    for (((path, _, part), nginx), own) in SAME.iter().zip(&expected).zip(&answers) {
        assert!(nginx.contains(part), "{path}: {nginx}");
        assert_eq!(nginx, own, "{path}");
    }
    check_logs(&server.directory);
}

/// The site needs two decisions, so nothing of it may be active.
fn check_import(text: &str) {
    for reason in REASONS {
        let mut lines = text.lines();
        assert!(
            lines.any(|line| line.starts_with("# - ") && line.contains(reason)),
            "{reason}\n{text}"
        );
    }
    let reasons: Vec<_> = text
        .lines()
        .filter(|line| line.starts_with("# - "))
        .collect();
    let different: HashSet<_> = reasons.iter().collect();
    assert_eq!(reasons.len(), different.len(), "{text}");
    let mut active = text.lines().filter(|line| !line.starts_with('#'));
    assert!(
        !active.any(|line| line.contains("root") || line.contains("upstream")),
        "{text}"
    );
}

/// 3lisx writes its log shortly after the answer.
fn check_logs(directory: &Path) {
    for name in ["access.log", "3lis.access.log"] {
        let nginx = logged_requests(&directory.join(format!("nginx-{name}")));
        assert_eq!(nginx.len(), SAME.len(), "{name}");
        let mut own = Vec::new();
        for _ in 0..100 {
            own = logged_requests(&directory.join(name));
            if own.len() == nginx.len() {
                break;
            }
            sleep(Duration::from_millis(50));
        }
        assert_eq!(nginx, own, "{name}");
    }
}

fn logged_requests(file: &Path) -> Vec<String> {
    let text = fs::read_to_string(file).unwrap();
    let requests = text.lines().filter_map(|line| line.split('"').nth(1));
    requests.map(str::to_owned).collect()
}
