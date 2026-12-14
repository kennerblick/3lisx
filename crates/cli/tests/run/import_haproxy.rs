//! Asks HAProxy, imports its configuration, and asks 3lisx the same.

use std::{
    fs,
    net::TcpStream,
    path::Path,
    process::{Child, Command},
    thread::sleep,
    time::Duration,
};

use crate::{
    common::{Running, create_certificate, free_port},
    import::{Ports, import, start_backend},
};

const MAIN: &str = r#"
global
    maxconn 100
    log stdout format raw local0
    crt-base DIRECTORY/haproxy
    ssl-default-bind-options ssl-min-ver TLSv1.2
    setenv BACKEND 127.0.0.1:BACKEND

defaults
    mode http
    option httplog
    option dontlognull
    option forwardfor
    timeout connect 5s
    timeout client 50s
    timeout server 50000

userlist people
    user me insecure-password secret
"#;

const SITES: &str = r#"
frontend secure
    bind 127.0.0.1:HTTPS ssl crt certificates/ alpn h2,http/1.1
    http-request set-header X-Forwarded-Proto https
    http-response set-header X-Frame-Options DENY
    use_backend api if { req.hdr(host),field(1,:) localhost } { path_beg /api/ }
    use_backend app if { hdr_dom(host) -i localhost }

frontend web
    bind 127.0.0.1:HTTP
    acl app hdr_dom(host) -i app.test
    acl private path_beg /private
    http-request set-header X-Forwarded-Proto http
    http-request redirect location https://new.test%[capture.req.uri] code 301 if { hdr_dom(host) -i moved.test } !{ path_beg /stay }
    http-request redirect prefix https://%[hdr(host),field(1,:),regsub(^www\.,,i)] if { hdr(host),field(1,:) -i www.prefix.test }
    http-request deny if { hdr_dom(host) -i closed.test } private !{ src 192.0.2.1 }
    redirect location /home code 302 if { hdr_dom(host) -i moved.test } { path /stay/here }
    use_backend api if app { path /exact } or app { path_beg /v1/ /v2/ } !{ path_beg /v2/old }
    use_backend app if app || { hdr_dom(host) -i closed.test moved.test }
    use_backend %[req.hdr(host),field(1,:),lower,map(DIRECTORY/haproxy/hosts.map)]

frontend mail
    mode tcp
    bind 127.0.0.1:MAIL
    default_backend letters

backend app
    balance roundrobin
    option httpchk GET /health
    http-request redirect location https://new.test/%[req.hdr(host),field(1,:)] if { path_beg /leave/ }
    server one "$BACKEND" check inter 1s

backend api
    server one 127.0.0.1:BACKEND maxconn 50

backend inside
    http-request auth unless { http_auth(people) }
    server one 127.0.0.1:BACKEND

backend letters
    mode tcp
    server one 127.0.0.1:BACKEND
"#;

const MAP: &str = "# Names and backends\nmapped.test  api\ninside.test inside\n";

/// Host and path of requests that both servers answer alike, with a part of the answer.
const SAME: [(&str, &str, &str); 18] = [
    ("localhost", "/", "200  DENY / localhost:"),
    ("localhost", "/a?b=c", " 127.0.0.1 https"),
    ("localhost", "/api/x?y=1", "200  DENY /api/x?y=1 localhost:"),
    ("app.test", "/", "200   / app.test:"),
    ("app.test", "/a%20b/c?d", "200   /a%20b/c?d "),
    ("a.app.test", "/", "200   / a.app.test:"),
    ("app.test", "/exact", "200   /exact "),
    ("app.test", "/v1/a", "200   /v1/a "),
    ("app.test", "/v2/old/a", "200   /v2/old/a "),
    ("app.test", "/leave/", "3xx https://new.test/app.test"),
    ("app.test", "/leave/now", "3xx https://new.test/app.test"),
    ("moved.test", "/a?b=c", "3xx https://new.test/a?b=c"),
    ("www.moved.test", "/", "3xx https://new.test/"),
    ("moved.test", "/stay/a", "200   /stay/a moved.test:"),
    ("moved.test", "/stay/here", "3xx http://moved.test:"),
    ("www.prefix.test", "/a?b", "3xx https://prefix.test/a?b"),
    ("mapped.test", "/", "200   / mapped.test:"),
    ("mapped.test", "/private", " 127.0.0.1 http"),
];

fn write_files(directory: &Path, ports: &Ports, backend: u16) {
    create_certificate(directory, "localhost");
    let read = |name: &str| fs::read_to_string(directory.join(name)).unwrap();
    // HAProxy wants the certificate and its key in the same file.
    let certificate = read("localhost") + &read("localhost.private");
    for (name, content) in [
        ("haproxy/main.cfg", MAIN),
        ("haproxy/sites.cfg", SITES),
        ("haproxy/hosts.map", MAP),
        ("haproxy/certificates/localhost.pem", &certificate),
    ] {
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let content = content
            .replace("DIRECTORY", &directory.display().to_string())
            .replace("127.0.0.1:BACKEND", &format!("127.0.0.1:{backend}"))
            .replace(":MAIL", &format!(":{}", free_port()))
            .replace(":HTTPS", &format!(":{}", ports.https))
            .replace(":HTTP", &format!(":{}", ports.http));
        fs::write(&path, content).unwrap();
    }
    restrict(&directory.join("haproxy/certificates/localhost.pem"));
}

/// Only the owner may read a file with a key.
fn restrict(path: &Path) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
}

/// Ends HAProxy also if a check fails.
struct HaProxy(Child);

impl Drop for HaProxy {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ask_haproxy(directory: &Path, ports: &Ports) -> Vec<String> {
    let mut command = Command::new("haproxy");
    for name in ["haproxy/main.cfg", "haproxy/sites.cfg"] {
        command.arg("-f").arg(directory.join(name));
    }
    let mut haproxy = HaProxy(command.arg("-db").spawn().unwrap());
    while TcpStream::connect(("127.0.0.1", ports.https)).is_err() {
        assert!(haproxy.0.try_wait().unwrap().is_none(), "HAProxy has ended");
        sleep(Duration::from_millis(50));
    }
    let ask = |host, path| ports.ask(directory, host, path);
    assert!(ask("closed.test", "/private").starts_with("403"));
    assert!(ask("closed.test", "/").starts_with("200"));
    assert!(ask("inside.test", "/").starts_with("401"));
    SAME.map(|(host, path, _)| ask(host, path)).into()
}

#[test]
fn imported_sites_answer_like_haproxy() {
    let ports = Ports {
        http: free_port(),
        https: free_port(),
    };
    let backend = start_backend();
    let mut expected = Vec::new();
    let mut notes = String::new();
    let server = Running::start("import-haproxy", |directory| {
        write_files(directory, &ports, backend);
        expected = ask_haproxy(directory, &ports);
        let files = ["main.cfg", "sites.cfg"].map(|name| directory.join("haproxy").join(name));
        let output = import("haproxy", &files);
        notes = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{notes}");
        String::from_utf8(output.stdout).unwrap()
    });

    let ask = |host, path| ports.ask(&server.directory, host, path);
    for ((host, path, part), haproxy) in SAME.iter().zip(&expected) {
        assert!(haproxy.contains(part), "{host}{path}: {haproxy}");
        assert_eq!(*haproxy, ask(host, path), "{host}{path}\n{notes}");
    }
    for (host, path) in [
        ("closed.test", "/"),
        ("closed.test", "/private"),
        ("inside.test", "/"),
    ] {
        assert!(ask(host, path).starts_with("421"), "{host} is not active");
    }
    for part in [
        "http-request: 3lisx cannot keep visitors out",
        "\"mail\" still needs HAProxy",
        "userlist: only counts where a rule asks for a password",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
    assert!(!notes.contains("secret"));
}
