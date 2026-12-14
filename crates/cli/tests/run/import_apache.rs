//! Asks Apache, imports its configuration, and asks 3lisx the same.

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

const MODULES: [&str; 16] = [
    "alias",
    "auth_basic",
    "authn_core",
    "authn_file",
    "authz_core",
    "authz_host",
    "authz_user",
    "dir",
    "headers",
    "mime",
    "mpm_event",
    "proxy",
    "proxy_http",
    "rewrite",
    "ssl",
    "status",
];

const MAIN: &str = r#"
ServerRoot "DIRECTORY/apache"
DefaultRuntimeDir DIRECTORY
PidFile DIRECTORY/apache.pid
ErrorLog DIRECTORY/error.log
ServerName unused.test
TypesConfig /dev/null
AddType text/html .html
AddType text/plain .txt
Listen 127.0.0.1:HTTP
<IfModule mod_ssl.c>
    Listen 127.0.0.1:HTTPS
</IfModule>
<Directory />
    AllowOverride None
    Require all denied
</Directory>
<FilesMatch "^\.ht">
    Require all denied
</FilesMatch>
<Location /server-status>
    SetHandler server-status
    Require local
</Location>
Define content DIRECTORY/www
<Directory ${content}>
    Require all granted
</Directory>
<Directory DIRECTORY/other>
    Require all granted
</Directory>
IncludeOptional sites/*.conf
"#;

const FILES: &str = r#"
<VirtualHost *:HTTPS>
    ServerName localhost
    DocumentRoot ${content}
    SSLEngine on
    SSLCertificateFile localhost
    SSLCertificateKeyFile localhost.private
    Header always set X-Frame-Options DENY
    Alias /shared DIRECTORY/other/shared
    ProxyPreserveHost On
    RequestHeader set X-Forwarded-Proto https
    ProxyPass /api http://127.0.0.1:BACKEND/api
</VirtualHost>
<VirtualHost *:HTTP>
    ServerName files.test
    DocumentRoot ${content}
    Redirect permanent /old https://new.test/old
    Redirect /page.html https://new.test/files/a.html
</VirtualHost>
"#;

const PROXY: &str = r#"
<VirtualHost *:HTTP>
    ServerName app.test
    ServerAlias *.app.test
    DocumentRoot DIRECTORY/www
    ProxyPreserveHost On
    RequestHeader set X-Forwarded-Proto http
    ProxyPass /files !
    ProxyPass / http://127.0.0.1:BACKEND/
</VirtualHost>
<VirtualHost *:HTTP>
    ServerName late.app.test
    Redirect / https://new.test/
</VirtualHost>
<VirtualHost *:HTTP>
    ServerName moved.test
    ServerAlias www.moved.test
    RewriteEngine on
    RewriteCond %{SERVER_NAME} ^www\.([a-z.]+)
    RewriteRule ^ https://%1%{REQUEST_URI} [R=301,L]
    RewriteCond %{HTTPS} off
    RewriteRule ^/(.*)$ https://new.test/$1 [R=301,L]
</VirtualHost>
<VirtualHost *:HTTP>
    ServerName closed.test
    ProxyPass / http://127.0.0.1:BACKEND/
    <Location /admin>
        AuthType Basic
        AuthName Private
        AuthUserFile users
        Require valid-user
    </Location>
</VirtualHost>
<VirtualHost *:HTTP>
    ServerName rules.test
    DocumentRoot DIRECTORY/other
    <Directory DIRECTORY/other>
        AllowOverride All
    </Directory>
</VirtualHost>
"#;

/// Host and path of requests that both servers answer alike, with a part of the answer.
const SAME: [(&str, &str, &str); 19] = [
    ("localhost", "/", "200  DENY start"),
    ("localhost", "/files/a.html", "200  DENY page"),
    ("localhost", "/files/a.txt", "200  DENY text"),
    ("localhost", "/shared/b.html", "200  DENY shared"),
    ("localhost", "/missing", "404  DENY "),
    ("localhost", "/api/x?y=1", "200  DENY /api/x?y=1 "),
    ("localhost", "/apix", "404"),
    ("files.test", "/", "200   start"),
    ("files.test", "/old", "3xx https://new.test/old"),
    ("files.test", "/old/a?b=c", "3xx https://new.test/old/a?b=c"),
    (
        "files.test",
        "/page.html",
        "3xx https://new.test/files/a.html",
    ),
    ("app.test", "/", "200   / app.test:"),
    ("app.test", "/a%20b/c?d", "200   /a%20b/c?d "),
    ("a.app.test", "/", "200   / a.app.test:"),
    ("late.app.test", "/", "200   / late.app.test:"),
    ("app.test", "/files/a.html", "200   page"),
    ("app.test", "/files/b.html", "404"),
    ("moved.test", "/a?b=c", "3xx https://new.test/a?b=c"),
    ("www.moved.test", "/a", "3xx https://moved.test/a"),
];

fn write_files(directory: &Path, ports: &Ports, backend: u16) {
    create_certificate(directory, "localhost");
    let modules = MODULES
        .map(|name| format!("LoadModule {name}_module /usr/lib/apache2/modules/mod_{name}.so\n"));
    let main = modules.concat() + MAIN;
    for (name, content) in [
        ("apache/apache2.conf", main.as_str()),
        ("apache/users", ""),
        ("apache/sites/files.conf", FILES),
        ("apache/sites/proxy.conf", PROXY),
        ("www/index.html", "start"),
        ("www/files/a.html", "page"),
        ("www/files/a.txt", "text"),
        ("www/.env", "secret"),
        ("other/shared/b.html", "shared"),
        ("other/.htaccess", "Redirect 403 /"),
    ] {
        let path = directory.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let content = content
            .replace("DIRECTORY", &directory.display().to_string())
            .replace("BACKEND", &backend.to_string())
            .replace(":HTTPS", &format!(":{}", ports.https))
            .replace(":HTTP", &format!(":{}", ports.http));
        fs::write(path, content).unwrap();
    }
    for name in ["localhost", "localhost.private"] {
        fs::copy(directory.join(name), directory.join("apache").join(name)).unwrap();
    }
}

/// Ends Apache also if a check fails.
struct Apache(Child);

impl Drop for Apache {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn ask_apache(directory: &Path, ports: &Ports) -> Vec<String> {
    let mut command = Command::new("apache2");
    let command = command.arg("-X").arg("-f");
    let mut apache = Apache(
        command
            .arg(directory.join("apache/apache2.conf"))
            .spawn()
            .unwrap(),
    );
    while TcpStream::connect(("127.0.0.1", ports.https)).is_err() {
        let log = || fs::read_to_string(directory.join("error.log"));
        assert!(apache.0.try_wait().unwrap().is_none(), "{:?}", log());
        sleep(Duration::from_millis(50));
    }
    let ask = |host, path| ports.ask(directory, host, path);
    assert!(ask("closed.test", "/admin").starts_with("401"));
    assert!(ask("rules.test", "/shared/b.html").starts_with("403"));
    SAME.map(|(host, path, _)| ask(host, path)).into()
}

#[test]
fn imported_sites_answer_like_apache() {
    let ports = Ports {
        http: free_port(),
        https: free_port(),
    };
    let backend = start_backend();
    let mut expected = Vec::new();
    let mut notes = String::new();
    let server = Running::start("import-apache", |directory| {
        write_files(directory, &ports, backend);
        expected = ask_apache(directory, &ports);
        let output = import("apache", &[directory.join("apache/apache2.conf")]);
        notes = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "{notes}");
        String::from_utf8(output.stdout).unwrap()
    });

    let ask = |host, path| ports.ask(&server.directory, host, path);
    for ((host, path, part), apache) in SAME.iter().zip(&expected) {
        assert!(apache.contains(part), "{host}{path}: {apache}");
        assert_eq!(*apache, ask(host, path), "{host}{path}\n{notes}");
    }
    assert!(ask("files.test", "/.env").starts_with("404"));
    for (host, path) in [
        ("closed.test", "/"),
        ("closed.test", "/admin"),
        ("rules.test", "/shared/b.html"),
    ] {
        assert!(ask(host, path).starts_with("421"), "{host} is not active");
    }
    assert!(ask("app.test", "/server-status").starts_with("3xx"));
    for part in [
        "2 are commented out",
        "proxy.conf:31: require: 3lisx cannot keep visitors out",
        "other/.htaccess:1: .htaccess: Apache also follows this file",
        "\"late.app.test\" already belongs to another site",
    ] {
        assert!(notes.contains(part), "{part}\n{notes}");
    }
}
