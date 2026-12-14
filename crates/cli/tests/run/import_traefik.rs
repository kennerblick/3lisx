//! Imports files of Traefik and checks that 3lisx answers as they demand.

use std::{fs, path::Path};

use crate::{
    common::{Running, create_certificate, free_port},
    import::{Ports, import, start_backend},
};

const STATIC: &str = r#"
[entryPoints.web]
address = "127.0.0.1:HTTP"

[entryPoints.websecure]
address = "127.0.0.1:HTTPS"

[entryPoints.websecure.http]
middlewares = ["frames@file"]

[entryPoints.websecure.http.tls]

[providers.docker]
exposedByDefault = false
"#;

const DYNAMIC: &str = r#"
http:
  routers:
    local: { rule: Host(`localhost`), service: backend, entryPoints: [websecure] }
    app:
      rule: (Host(`app.test`) || Host(`*.app.test`)) && (PathPrefix(`/a`) || Path(`/b`))
      service: backend
      entryPoints: [web]
    moved: { rule: Host(`moved.test`), service: backend, entryPoints: [web], middlewares: [https] }
    www: { rule: Host(`www.test`), service: backend, entryPoints: [web], middlewares: [bare] }
    closed: { rule: Host(`closed.test`), service: backend, entryPoints: [web] }
    secret:
      rule: Host(`closed.test`) && PathPrefix(`/admin`)
      service: backend
      entryPoints: [web]
      middlewares: [password]
  middlewares:
    frames: { headers: { frameDeny: true } }
    https: { redirectScheme: { scheme: https } }
    bare: { redirectRegex: { regex: '^http://www\.(.*)', replacement: 'http://${1}' } }
    password: { basicAuth: { users: [ 'me:hash-of-a-password' ] } }
  services:
    backend: { loadBalancer: { servers: [ { url: 'http://127.0.0.1:BACKEND' } ] } }
tls:
  certificates: [ { certFile: DIRECTORY/localhost, keyFile: DIRECTORY/localhost.private } ]
"#;

const COMPOSE: &str = "
services:
  '127.0.0.1':
    labels:
      - traefik.enable=true
      - traefik.http.routers.labels.rule=Host(`labels.test`)
      - traefik.http.routers.labels.entrypoints=web
      - traefik.http.services.labels.loadbalancer.server.port=BACKEND
  off:
    labels: [ 'traefik.http.routers.off.rule=Host(`off.test`)' ]
";

fn write_files(directory: &Path, ports: &Ports, backend: u16) {
    create_certificate(directory, "localhost");
    for (name, content) in [
        ("traefik.toml", STATIC),
        ("dynamic.yml", DYNAMIC),
        ("compose.yml", COMPOSE),
    ] {
        let content = content
            .replace("DIRECTORY", &directory.display().to_string())
            .replace("BACKEND", &backend.to_string())
            .replace("HTTPS", &ports.https.to_string())
            .replace("HTTP", &ports.http.to_string());
        fs::write(directory.join(name), content).unwrap();
    }
}

#[test]
fn imported_routers_answer_as_described() {
    let ports = Ports {
        http: free_port(),
        https: free_port(),
    };
    let backend = start_backend();
    let mut notes = String::new();
    let server = Running::start("import-traefik", |directory| {
        write_files(directory, &ports, backend);
        let files = ["traefik.toml", "dynamic.yml", "compose.yml"];
        let files = files.map(|name| directory.join(name));
        let output = import("traefik", &files);
        notes = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{notes}");
        String::from_utf8(output.stdout).unwrap()
    });

    let target = format!("3xx http://test:{}/x?y=1", ports.http);
    for (host, path, expected) in [
        ("localhost", "/x?y=1", "200  DENY /x?y=1 localhost:"),
        ("app.test", "/a/b", "200   /a/b app.test:"),
        ("app.test", "/b", "200   /b app.test:"),
        ("c.app.test", "/a", "200   /a c.app.test:"),
        ("app.test", "/other", "404"),
        ("moved.test", "/x?y=1", "3xx https://moved.test/x?y=1"),
        ("www.test", "/x?y=1", &target),
        ("labels.test", "/", "200   / labels.test:"),
        ("closed.test", "/", "421"),
        ("closed.test", "/admin", "421"),
        ("off.test", "/", "421"),
    ] {
        let answer = ports.ask(&server.directory, host, path);
        assert!(answer.starts_with(expected), "{host}{path}: {answer}");
    }
    assert!(!notes.contains("hash-of-a-password"), "{notes}");
    for part in [
        "5 sites can be used, 1 are commented out",
        "http.middlewares.password.basicAuth: 3lisx cannot keep visitors out",
        "traefik: Traefik does not use this container",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
}
