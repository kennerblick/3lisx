//! Asks NGINX with the PHP rules of 3lis.de, imports them, and asks 3lisx the same.

use std::{
    fs,
    io::{Read, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::Path,
    thread::spawn,
};

use crate::{
    common::{Running, create_certificate, free_port},
    nginx::{Ports, import, start_backend, start_nginx},
};

const MAIN: &str = r"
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
    server {
        listen 127.0.0.1:HTTP;
        listen 127.0.0.1:OTHER;
        server_name php.test;
        root DIRECTORY/www;
        index index.html index.php;
        include snippets/honeypot.conf;
        location / { try_files $uri $uri/ =404; }
        location ^~ /files/ { }
        location /portsentry/ {
            location ~ \.php$ {
                include snippets/fastcgi-php.conf;
                fastcgi_pass unix:DIRECTORY/php.sock;
            }
        }
        location ~ \.php$ {
            include snippets/fastcgi-php.conf;
            fastcgi_pass unix:DIRECTORY/php.sock;
        }
        location ~ /\.ht { deny all; }
    }
}
";

/// deploy/nginx-3lis-php-honeypot.conf of attack-monitor, with other addresses.
pub const HONEYPOT: &str = r"
location = /lernen/index.php {
    include snippets/fastcgi-php.conf;
    fastcgi_pass unix:DIRECTORY/php.sock;
    fastcgi_param SCRIPT_FILENAME $request_filename;
    include fastcgi_params;
}
location ~ \.php(?:$|/) {
    proxy_pass http://127.0.0.1:BACKEND;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
}
";

/// As Debian and Ubuntu install it.
pub const FASTCGI_PHP: &str = r"
fastcgi_split_path_info ^(.+?\.php)(/.*)$;
try_files $fastcgi_script_name =404;
set $path_info $fastcgi_path_info;
fastcgi_param PATH_INFO $path_info;
fastcgi_index index.php;
fastcgi_param SCRIPT_FILENAME $document_root$fastcgi_script_name;
include fastcgi_params;
";

pub const PARAMETERS: &str = r"
fastcgi_param  QUERY_STRING       $query_string;
fastcgi_param  REQUEST_METHOD     $request_method;
fastcgi_param  CONTENT_TYPE       $content_type;
fastcgi_param  CONTENT_LENGTH     $content_length;
fastcgi_param  SCRIPT_NAME        $fastcgi_script_name;
fastcgi_param  REQUEST_URI        $request_uri;
fastcgi_param  DOCUMENT_URI       $document_uri;
fastcgi_param  DOCUMENT_ROOT      $document_root;
fastcgi_param  SERVER_PROTOCOL    $server_protocol;
fastcgi_param  REQUEST_SCHEME     $scheme;
fastcgi_param  HTTPS              $https if_not_empty;
fastcgi_param  GATEWAY_INTERFACE  CGI/1.1;
fastcgi_param  SERVER_SOFTWARE    nginx/$nginx_version;
fastcgi_param  REMOTE_ADDR        $remote_addr;
fastcgi_param  REMOTE_PORT        $remote_port;
fastcgi_param  REMOTE_USER        $remote_user;
fastcgi_param  SERVER_ADDR        $server_addr;
fastcgi_param  SERVER_PORT        $server_port;
fastcgi_param  SERVER_NAME        $server_name;
fastcgi_param  REDIRECT_STATUS    200;
";

/// Paths that both servers answer alike, with a part of the answer. `PHP` is what a script
/// sees, the honeypot answers with path and host.
const SAME: [(&str, &str); 17] = [
    ("/", "start"),
    ("/a.txt", "text"),
    ("/missing", "404"),
    ("/wp-login.php", "/wp-login.php php.test"),
    ("/real.php?a=b", "/real.php?a=b php.test"),
    ("/a/b/x.php", "/a/b/x.php php.test"),
    ("/real.php/more", "/real.php/more php.test"),
    (
        "/lernen/index.php?a=b%20c",
        "PHP /lernen/index.php a=b%20c 200",
    ),
    ("/lernen/", "PHP /lernen/index.php"),
    ("/lernen/other.php", "/lernen/other.php php.test"),
    ("/lernen/index.php/x", "/lernen/index.php/x php.test"),
    (
        "/portsentry/list.php?q=1",
        "PHP /portsentry/list.php q=1 200",
    ),
    ("/portsentry/", "PHP /portsentry/index.php"),
    ("/portsentry/missing.php", "404"),
    ("/files/a.txt", "more"),
    ("/files/missing.php", "404"),
    ("/portsentry.php", "/portsentry.php php.test"),
];

/// NGINX shows the source code here, 3lisx never does.
const SOURCE_CODE: [&str; 3] = ["/files/hidden.php", "/real.php.bak", "/copy.PHP"];

fn write_files(directory: &Path, ports: &Ports, backend: u16) {
    const SOURCE: &str = "<?php $password = 1;";
    create_certificate(directory, "localhost");
    for (name, content) in [
        ("nginx/nginx.conf", MAIN),
        ("nginx/snippets/honeypot.conf", HONEYPOT),
        ("nginx/snippets/fastcgi-php.conf", FASTCGI_PHP),
        ("nginx/fastcgi_params", PARAMETERS),
        ("www/index.html", "start"),
        ("www/a.txt", "text"),
        ("www/files/a.txt", "more"),
        ("www/real.php", SOURCE),
        ("www/lernen/index.php", SOURCE),
        ("www/lernen/other.php", SOURCE),
        ("www/portsentry/index.php", SOURCE),
        ("www/portsentry/list.php", SOURCE),
        ("www/files/hidden.php", SOURCE),
        ("www/real.php.bak", SOURCE),
        ("www/copy.PHP", SOURCE),
    ] {
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let content = content
            .replace("DIRECTORY", &directory.display().to_string())
            .replace("BACKEND", &backend.to_string())
            .replace(":OTHER", &format!(":{}", ports.https))
            .replace(":HTTP", &format!(":{}", ports.http));
        fs::write(path, content).unwrap();
    }
}

/// Answers like php-fpm, but every script shows what it was asked.
pub fn start_php(directory: &Path) {
    let listener = UnixListener::bind(directory.join("php.sock")).unwrap();
    let root = directory.join("www").display().to_string();
    spawn(move || {
        for connection in listener.incoming() {
            run_script(connection.unwrap(), &root);
        }
    });
}

fn run_script(mut connection: UnixStream, root: &str) {
    let parameters = read_parameters(&mut connection);
    let find = |wanted: &str| {
        let mut all = parameters.iter().rev();
        let found = all.find(|(name, _)| name == wanted);
        found.map(|(_, value)| value.as_str()).unwrap_or_default()
    };
    let script = find("SCRIPT_FILENAME").strip_prefix(root);
    let answer = format!(
        "Content-Type: text/plain\r\n\r\nPHP {} {} {} {} {}{}",
        script.unwrap_or("somewhere else"),
        find("QUERY_STRING"),
        find("REDIRECT_STATUS"),
        find("REMOTE_ADDR"),
        find("REQUEST_URI"),
        find("PATH_INFO"),
    );
    let length = u16::try_from(answer.len()).unwrap().to_be_bytes();
    let head = [1, 6, 0, 1, length[0], length[1], 0, 0];
    let end = [1, 3, 0, 1, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let records = [&head, answer.as_bytes(), &end].concat();
    let _ = connection.write_all(&records);
}

/// Reads the whole request.
fn read_parameters(connection: &mut UnixStream) -> Vec<(String, String)> {
    const PARAMETERS: u8 = 4;
    const BODY: u8 = 5;
    let mut text = Vec::new();
    loop {
        let mut head = [0; 8];
        connection.read_exact(&mut head).unwrap();
        let length = usize::from(u16::from_be_bytes([head[4], head[5]]));
        let mut content = vec![0; length + usize::from(head[6])];
        connection.read_exact(&mut content).unwrap();
        match head[1] {
            PARAMETERS => text.extend_from_slice(&content[..length]),
            BODY if length == 0 => break,
            _ => {}
        }
    }
    let mut rest = &text[..];
    let mut parameters = Vec::new();
    while !rest.is_empty() {
        let (name, value) = (take_length(&mut rest), take_length(&mut rest));
        parameters.push((take(&mut rest, name), take(&mut rest, value)));
    }
    parameters
}

fn take_length(rest: &mut &[u8]) -> usize {
    let size = if rest[0] < 128 { 1 } else { 4 };
    let (bytes, others) = rest.split_at(size);
    *rest = others;
    let add = |sum, byte: &u8| sum << 8 | usize::from(*byte);
    bytes.iter().fold(0, add) & 0x7fff_ffff
}

fn take(rest: &mut &[u8], length: usize) -> String {
    let (text, others) = rest.split_at(length);
    *rest = others;
    String::from_utf8(text.to_vec()).unwrap()
}

#[test]
fn php_rules_of_3lis_de_answer_like_nginx() {
    let ports = Ports {
        http: free_port(),
        https: free_port(),
    };
    let backend = start_backend();
    let ask_all = |directory: &Path, paths: &[&str]| -> Vec<String> {
        let paths = paths.iter();
        paths
            .map(|path| ports.ask(directory, "php.test", path))
            .collect()
    };
    let paths = SAME.map(|(path, _)| path);
    let mut expected = Vec::new();
    let mut open = Vec::new();
    let server = Running::start("import-php", |directory| {
        write_files(directory, &ports, backend);
        start_php(directory);
        let mut nginx = start_nginx(directory, ports.http);
        expected = ask_all(directory, &paths);
        open = ask_all(directory, &SOURCE_CODE);
        nginx.kill().unwrap();
        nginx.wait().unwrap();
        let output = import("nginx", &[directory.join("nginx/nginx.conf")]);
        let notes = String::from_utf8(output.stderr).unwrap();
        let first = "1 sites can be used, 0 are commented out";
        assert!(notes.contains(first), "{notes}");
        String::from_utf8(output.stdout).unwrap()
    });

    let answers = ask_all(&server.directory, &paths);
    for (((path, part), nginx), own) in SAME.iter().zip(&expected).zip(&answers) {
        assert!(nginx.contains(part), "{path}: {nginx}");
        // The backend gets more headers from 3lisx, and the port in `Host`.
        let who_and_what = |answer: &str| answer.split("php.test").next().map(str::to_owned);
        assert_eq!(who_and_what(nginx), who_and_what(own), "{path}");
    }
    let closed = ask_all(&server.directory, &SOURCE_CODE);
    for ((path, nginx), own) in SOURCE_CODE.iter().zip(&open).zip(&closed) {
        assert!(nginx.contains("$password"), "{path}: {nginx}");
        assert!(!own.contains("$password"), "{path}: {own}");
    }
}
