//! Imports a Caddyfile and checks that 3lisx answers as it demands.

use std::{fs, path::Path};

use crate::{
    common::{Running, create_certificate, free_port},
    import::{Ports, import, start_backend},
};

const MAIN: &str = r#"
{
    http_port HTTP
    https_port HTTPS
    default_bind 127.0.0.1
}

(proxy) {
    reverse_proxy 127.0.0.1:{args[0]}
}

localhost {
    tls DIRECTORY/localhost DIRECTORY/localhost.private
    header X-Frame-Options DENY
    file_server
    root * DIRECTORY/www
    handle_path /shared/* {
        root * DIRECTORY/other/shared
        file_server
    }
    @backend path /api/*
    handle @backend {
        import proxy BACKEND
    }
}

import sites/*
"#;

const SITES: &str = r#"
http://app.test, http://*.app.test {
    redir /old/* https://new.test{uri} permanent
    import proxy BACKEND
}

http://moved.test {
    redir https://{host}{uri}
}

http://closed.test {
    import proxy BACKEND
    basic_auth /admin/* {
        me hash-of-a-password
    }
}

http://files.test {
    root * DIRECTORY/www
    file_server
}
"#;

fn write_files(directory: &Path, ports: &Ports, backend: u16) {
    create_certificate(directory, "localhost");
    for (name, content) in [
        ("Caddyfile", MAIN),
        ("sites/all.caddy", SITES),
        ("www/index.html", "start"),
        ("www/a.txt", "text"),
        ("www/.hidden", "hidden"),
        ("other/shared/b.html", "shared"),
    ] {
        let content = content
            .replace("DIRECTORY", &directory.display().to_string())
            .replace("BACKEND", &backend.to_string())
            .replace("HTTPS", &ports.https.to_string())
            .replace("HTTP", &ports.http.to_string());
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

#[test]
fn imported_sites_answer_as_described() {
    let ports = Ports {
        http: free_port(),
        https: free_port(),
    };
    let backend = start_backend();
    let mut notes = String::new();
    let server = Running::start("import-caddy", |directory| {
        write_files(directory, &ports, backend);
        let output = import("caddy", &[directory.join("Caddyfile")]);
        notes = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{notes}");
        String::from_utf8(output.stdout).unwrap()
    });

    for (host, path, expected) in [
        ("localhost", "/", "200  DENY start"),
        ("localhost", "/a.txt", "200  DENY text"),
        ("localhost", "/.hidden", "404"),
        ("localhost", "/shared/b.html", "200  DENY shared"),
        ("localhost", "/api/x?y=1", "200  DENY /api/x?y=1 localhost:"),
        ("app.test", "/a?b", "200   /a?b app.test:"),
        ("app.test", "/old/a?b", "3xx https://new.test/old/a?b"),
        ("c.app.test", "/a", "200   /a c.app.test:"),
        ("moved.test", "/x?y=1", "3xx https://moved.test/x?y=1"),
        ("files.test", "/a.txt", "200   text"),
        ("closed.test", "/", "421"),
        ("closed.test", "/admin/x", "421"),
    ] {
        let answer = ports.ask(&server.directory, host, path);
        assert!(answer.starts_with(expected), "{host}{path}: {answer}");
    }
    assert!(!notes.contains("hash-of-a-password"), "{notes}");
    for part in [
        "1 are commented out",
        "all.caddy:13: basic_auth: 3lisx cannot keep visitors out",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
}
