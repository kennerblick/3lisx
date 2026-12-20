//! Asks NGINX, imports its configuration, and asks 3lisx the same.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Output},
    thread::{sleep, spawn},
    time::Duration,
};

use crate::common::{Running, create_certificate, free_port};

const MAIN: &str = r#"
daemon off;
master_process off;
pid DIRECTORY/nginx.pid;
events { worker_connections 64; }
http {
    access_log off;
    client_body_temp_path DIRECTORY/temp;
    proxy_temp_path DIRECTORY/temp;
    fastcgi_temp_path DIRECTORY/temp;
    uwsgi_temp_path DIRECTORY/temp;
    scgi_temp_path DIRECTORY/temp;
    types { text/html html; text/plain txt; }
    map $http_upgrade $connection_upgrade { default upgrade; '' close; }
    upstream backend { server 127.0.0.1:BACKEND; keepalive 4; }
    ssl_certificate localhost;
    ssl_certificate_key localhost.private;
    include sites/*.conf;
}
"#;

const FILES: &str = r#"
server {
    listen 127.0.0.1:HTTPS ssl;
    server_name localhost;
    root DIRECTORY/www;
    add_header X-Frame-Options DENY always;
    location / { try_files $uri $uri/ =404; }
    location /shared/ { alias DIRECTORY/other/shared/; }
    location /api/ { include proxy.inc; proxy_pass http://backend; }
}
server {
    listen 127.0.0.1:HTTP;
    server_name files.test;
    root DIRECTORY/www;
    location = /old { return 301 https://$host/new?from=old; }
    location ~ \.txt$ { expires 30d; }
    location ~ /\. { deny all; }
}
"#;

const PROXY: &str = r#"
server {
    listen 127.0.0.1:HTTP default_server;
    server_name _;
    return 444;
}
server {
    listen 127.0.0.1:HTTP;
    server_name app.test *.app.test;
    client_max_body_size 1m;
    location / { include proxy.inc; proxy_pass http://backend/; }
    location /files/ { root DIRECTORY/www; }
}
server {
    listen 127.0.0.1:HTTP;
    server_name moved.test;
    return 301 https://new.test$request_uri;
}
server {
    listen 127.0.0.1:HTTP;
    server_name closed.test;
    include proxy.inc;
    location / { proxy_pass http://backend; }
    location /admin { auth_basic Private; auth_basic_user_file users; proxy_pass http://backend; }
}
"#;

const PROXY_HEADERS: &str = "
proxy_http_version 1.1;
proxy_set_header Host $http_host;
proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
proxy_set_header X-Forwarded-Proto $scheme;
proxy_set_header Upgrade $http_upgrade;
proxy_set_header Connection $connection_upgrade;
";

/// Host and path of requests that both servers answer alike, with a part of the answer.
const SAME: [(&str, &str, &str); 19] = [
    ("localhost", "/", "200  DENY start"),
    ("localhost", "/files/a.html", "200  DENY page"),
    ("localhost", "/files/a.txt", "200  DENY text"),
    ("localhost", "/shared/b.html", "200  DENY shared"),
    ("localhost", "/missing", "404  DENY "),
    ("localhost", "/api/x?y=1", "200  DENY /api/x?y=1 localhost:"),
    ("localhost", "/api/x", " 127.0.0.1 https"),
    ("files.test", "/", "200   start"),
    ("files.test", "/files/a.txt", "200   text"),
    ("files.test", "/old", "3xx https://files.test"),
    ("app.test", "/", "200   / app.test:"),
    ("app.test", "/a%20b/c?d", "200   /a%20b/c?d "),
    ("app.test", "/a", " 127.0.0.1 http"),
    ("a.app.test", "/", "200   / a.app.test:"),
    ("app.test", "/files/a.html", "200   page"),
    ("app.test", "/files/", "200   list"),
    ("app.test", "/files/b.html", "404"),
    ("moved.test", "/a?b=c", "3xx https://new.test/a?b=c"),
    ("moved.test", "/", "3xx https://new.test/"),
];

pub struct Ports {
    pub http: u16,
    pub https: u16,
}

impl Ports {
    /// Status, target of a redirect, `X-Frame-Options` and, after a success, the content.
    pub fn ask(&self, directory: &Path, host: &str, path: &str) -> String {
        let (scheme, port) = match host {
            "localhost" => ("https", self.https),
            _ => ("http", self.http),
        };
        let format = "\n%{http_code} %{redirect_url} %header{x-frame-options}";
        let output = Command::new("curl")
            .args(["--silent", "--noproxy", "*", "--max-time", "10"])
            .args(["--write-out", format])
            .arg("--cacert")
            .arg(directory.join("localhost"))
            .args(["--resolve", &format!("{host}:{port}:127.0.0.1")])
            .arg(format!("{scheme}://{host}:{port}{path}"))
            .output()
            .unwrap();
        let text = String::from_utf8(output.stdout).unwrap();
        let (content, answer) = text.rsplit_once('\n').unwrap();
        match answer.as_bytes()[0] {
            b'2' => format!("{answer} {}", content.trim()),
            // 3lisx always redirects with the same status.
            b'3' => format!("3xx{}", &answer[3..]),
            _ => format!("{answer} "),
        }
    }

    fn ask_all(&self, directory: &Path) -> Vec<String> {
        let answers = SAME
            .iter()
            .map(|(host, path, _)| self.ask(directory, host, path));
        answers.collect()
    }
}

/// Answers every request with what it received.
pub fn start_backend() -> u16 {
    start_named_backend("")
}

/// The same, with a name in front.
pub fn start_named_backend(name: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    spawn(move || {
        for connection in listener.incoming() {
            spawn(move || answer(name, &connection.unwrap()));
        }
    });
    port
}

fn answer(name: &str, connection: &TcpStream) {
    let lines = BufReader::new(connection).lines();
    let head: Vec<String> = lines
        .map_while(Result::ok)
        .take_while(|line| !line.is_empty())
        .collect();
    let Some(request) = head.first() else { return };
    let header = |name: &str| {
        let mut headers = head.iter().filter_map(|line| line.split_once(": "));
        let found = headers.find(|(known, _)| known.eq_ignore_ascii_case(name));
        found.map_or("-", |(_, value)| value)
    };
    let content = format!(
        "{name}{} {} {} {}",
        request.split(' ').nth(1).unwrap(),
        header("host"),
        header("x-forwarded-for"),
        header("x-forwarded-proto"),
    );
    let length = content.len();
    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {length}\r\nConnection: close");
    let mut connection = connection;
    let _ = write!(connection, "{head}\r\n\r\n{content}");
}

fn write_files(directory: &Path, ports: &Ports, backend: u16) {
    create_certificate(directory, "localhost");
    for (name, content) in [
        ("nginx/nginx.conf", MAIN),
        ("nginx/proxy.inc", PROXY_HEADERS),
        ("nginx/users", ""),
        ("nginx/sites/files.conf", FILES),
        ("nginx/sites/proxy.conf", PROXY),
        ("nginx/sites/.hidden.conf", "nonsense"),
        ("www/index.html", "start"),
        ("www/files/index.html", "list"),
        ("www/files/a.html", "page"),
        ("www/files/a.txt", "text"),
        ("www/.env", "secret"),
        ("other/shared/b.html", "shared"),
    ] {
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let content = content
            .replace("DIRECTORY", &directory.display().to_string())
            .replace("BACKEND", &backend.to_string())
            .replace("HTTPS", &ports.https.to_string())
            .replace("HTTP", &ports.http.to_string());
        fs::write(path, content).unwrap();
    }
    for name in ["localhost", "localhost.private"] {
        fs::copy(directory.join(name), directory.join("nginx").join(name)).unwrap();
    }
}

/// Returns as soon as it answers on the port.
pub fn start_nginx(directory: &Path, port: u16) -> Child {
    let mut nginx = Command::new("nginx")
        .arg("-e")
        .arg(directory.join("error.log"))
        .arg("-c")
        .arg(directory.join("nginx/nginx.conf"))
        .spawn()
        .unwrap();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(nginx.try_wait().unwrap().is_none(), "nginx has ended");
        sleep(Duration::from_millis(50));
    }
    nginx
}

fn ask_nginx(directory: &Path, ports: &Ports) -> Vec<String> {
    let mut nginx = start_nginx(directory, ports.https);
    let answers = ports.ask_all(directory);
    assert!(
        ports
            .ask(directory, "closed.test", "/admin")
            .starts_with("401")
    );
    nginx.kill().unwrap();
    nginx.wait().unwrap();
    answers
}

pub fn import(program: &str, files: &[PathBuf]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_3lisx-migrate"));
    command.args(["import", program]).args(files);
    command.output().unwrap()
}

#[test]
fn imported_sites_answer_like_nginx() {
    let ports = Ports {
        http: free_port(),
        https: free_port(),
    };
    let backend = start_backend();
    let mut expected = Vec::new();
    let mut notes = String::new();
    let server = Running::start("import", |directory| {
        write_files(directory, &ports, backend);
        expected = ask_nginx(directory, &ports);
        let output = import("nginx", &[directory.join("nginx/nginx.conf")]);
        notes = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{notes}");
        String::from_utf8(output.stdout).unwrap()
    });

    let answers = ports.ask_all(&server.directory);
    for (((host, path, part), nginx), own) in SAME.iter().zip(&expected).zip(&answers) {
        assert!(nginx.contains(part), "{host}{path}: {nginx}");
        assert_eq!(nginx, own, "{host}{path}");
    }
    let ask = |host, path| ports.ask(&server.directory, host, path);
    assert!(ask("files.test", "/.env").starts_with("404"));
    for path in ["/", "/admin"] {
        assert!(ask("closed.test", path).starts_with("421"), "not active");
    }
    for part in [
        "4 sites can be used, 1 are commented out",
        "proxy.conf:24: auth_basic: ",
        "proxy.conf:2: server: a site needs host names",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
}

#[test]
fn mistakes_are_found_where_they_are() {
    let directory = std::env::temp_dir().join(format!("elisx-mistakes-{}", std::process::id()));
    fs::create_dir(&directory).unwrap();
    let main = [directory.join("nginx.conf")];
    for (text, expected) in [
        ("http {", "nginx.conf:1: a block is not closed"),
        ("http { include missing.conf; }", "missing.conf"),
        ("include nginx.conf;", "include each other"),
        ("events {}", "0 sites can be used, 0 are commented out"),
        (
            "server { listen 80; }",
            "nginx.conf is only a part of a configuration",
        ),
    ] {
        fs::write(&main[0], text).unwrap();
        let output = import("nginx", &main);
        let message = String::from_utf8(output.stderr).unwrap();
        assert_eq!(output.status.code(), Some(1), "{text}");
        assert!(message.contains(expected), "{message}");
    }
    fs::remove_dir_all(&directory).unwrap();
    assert_eq!(
        import("nginx", &main).status.code(),
        Some(2),
        "does not exist"
    );
}
