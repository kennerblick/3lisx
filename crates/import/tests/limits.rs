//! Files that would use up the memory or never end are refused with a reason.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::mpsc,
    thread,
    time::Duration,
};

use elisx_import::{Import, apache, caddy, haproxy, nginx, traefik};

type Importer = fn(&Path) -> Result<Import, String>;

const NGINX: Importer = nginx::import;
const APACHE: Importer = apache::import;
const CADDY: Importer = caddy::import;
const HAPROXY: Importer = |path| haproxy::import(&[path]);
const TRAEFIK: Importer = |path| traefik::import(&[path]);

const ALL: [(&str, Importer); 5] = [
    ("nginx.conf", NGINX),
    ("apache2.conf", APACHE),
    ("Caddyfile", CADDY),
    ("haproxy.cfg", HAPROXY),
    ("traefik.yml", TRAEFIK),
];

/// Those that can include other files, and how.
const INCLUDING: [(&str, Importer, &str, &str); 3] = [
    ("nginx.conf", NGINX, "include ", ";\n"),
    ("apache2.conf", APACHE, "Include ", "\n"),
    ("Caddyfile", CADDY, "import ", "\n"),
];

struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        let name = format!("elisx-import-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(name);
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, content: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Why the file is refused. Fails if that takes too long.
fn refusal(import: Importer, path: &Path) -> String {
    let (sender, result) = mpsc::channel();
    let name = path.to_owned();
    thread::spawn(move || sender.send(import(&name)));
    match result.recv_timeout(Duration::from_secs(60)) {
        Ok(Err(message)) => message,
        Ok(Ok(_)) => panic!("{} was not refused", path.display()),
        Err(_) => panic!("{} takes too long", path.display()),
    }
}

#[test]
fn pipes_and_devices_are_not_read() {
    let directory = Directory::new("pipes");
    let pipe = directory.0.join("pipe");
    let made = Command::new("mkfifo").arg(&pipe).status().unwrap();
    assert!(made.success());
    for file in [&pipe, Path::new("/dev/zero")] {
        for (name, import) in ALL {
            let message = refusal(import, file);
            assert!(message.contains("not a regular file"), "{name}: {message}");
        }
        for (name, import, include, end) in INCLUDING {
            let text = format!("{include}{}{end}", file.display());
            let message = refusal(import, &directory.write(name, &text));
            assert!(message.contains("not a regular file"), "{name}: {message}");
        }
    }
}

#[test]
fn large_files_are_refused() {
    let directory = Directory::new("large");
    let large = directory.write("large", &"# comment\n".repeat(1_700_000));
    for (name, import) in ALL {
        let message = refusal(import, &large);
        assert!(message.contains("larger than 16 MiB"), "{name}: {message}");
    }
}

#[test]
fn files_that_include_each_other_end() {
    let directory = Directory::new("bomb");
    for (name, import, include, end) in INCLUDING {
        for level in 0..12 {
            let next = directory.0.join(format!("{name}-{}", level + 1));
            let line = format!("{include}{}{end}", next.display());
            directory.write(&format!("{name}-{level}"), &line.repeat(10));
        }
        directory.write(&format!("{name}-12"), "");
        let message = refusal(import, &directory.0.join(format!("{name}-0")));
        assert!(message.contains("include each other"), "{name}: {message}");
    }
}

/// Each line makes the text of the one before longer.
fn growing(first: &str, next: fn(usize) -> String) -> String {
    let lines: String = (1..40).map(next).collect();
    format!("{first}{lines}")
}

#[test]
fn variables_cannot_multiply() {
    let directory = Directory::new("variables");
    let apache = growing("Define a0 0123456789\n", |n| {
        format!("Define a{n} ${{a{0}}}${{a{0}}}\n", n - 1)
    });
    let haproxy = growing("global\nsetenv a0 0123456789\n", |n| {
        format!("setenv a{n} \"$a{0}$a{0}\"\n", n - 1)
    });
    let snippets = growing("", |n| {
        let words = "{args[0]}".repeat(8);
        format!("(s{n}) {{\nimport s{} {words}\n}}\n", n + 1)
    });
    let caddy = format!("{snippets}a.example {{\nimport s1 0123456789\n}}\n");
    let text = "x".repeat(1 << 20);
    let aliases = format!("a: &a {text}\nb: [{}]\n", "*a,".repeat(10_000));
    for (name, import, text, expected) in [
        ("apache2.conf", APACHE, apache, "too long"),
        ("haproxy.cfg", HAPROXY, haproxy, "too long"),
        ("Caddyfile", CADDY, caddy, "too long"),
        ("traefik.yml", TRAEFIK, aliases, "too many settings"),
    ] {
        let message = refusal(import, &directory.write(name, &text));
        assert!(message.contains(expected), "{name}: {message}");
    }
}

#[test]
fn the_number_of_settings_is_limited() {
    let directory = Directory::new("settings");
    for (name, import, setting) in [
        ("nginx.conf", NGINX, "a;"),
        ("apache2.conf", APACHE, "a\n"),
        ("Caddyfile", CADDY, "a\n"),
        ("haproxy.cfg", HAPROXY, "global\n"),
        ("traefik.toml", TRAEFIK, "a=1\n"),
        ("traefik.yml", TRAEFIK, "- 1\n"),
    ] {
        let text = setting.repeat(1_100_000);
        let message = refusal(import, &directory.write(name, &text));
        assert!(message.contains("too many settings"), "{name}: {message}");
    }
    let nested = format!("{}=1", vec!["a"; 100_000].join("."));
    refusal(TRAEFIK, &directory.write("nested.toml", &nested));
}

#[test]
fn large_real_configurations_are_translated() {
    let directory = Directory::new("real");
    let networks =
        (0..200_000).map(|n| format!("10.{}.{}.{} 1;\n", n >> 16, n >> 8 & 255, n & 255));
    let networks: String = networks.collect();
    let site = |n| {
        format!(
            "server {{ listen 80; server_name s{n}.example; \
             return 301 https://a.example$request_uri; }}\n"
        )
    };
    let sites: String = (0..2000).map(site).collect();
    directory.write("sites.conf", &sites);
    let text = format!("http {{\ngeo $known {{\n{networks}}}\ninclude sites.conf;\n}}");
    let import = NGINX(&directory.write("nginx.conf", &text)).unwrap();
    assert!(import.text.contains("s1999.example"));

    let router =
        |n| format!("[http.routers.r{n}]\nrule = \"Host(`s{n}.example`)\"\nservice = \"app\"\n");
    let routers: String = (0..2000).map(router).collect();
    let text = format!(
        "[entryPoints.web]\naddress = \":80\"\n{routers}\
         [[http.services.app.loadBalancer.servers]]\nurl = \"http://127.0.0.1:8080\"\n"
    );
    let import = TRAEFIK(&directory.write("traefik.toml", &text)).unwrap();
    assert!(import.text.contains("s1999.example"));
}

/// The fuzzer uses files that only exist in the memory.
#[test]
fn given_files_can_include_each_other() {
    type Files<'a> = &'a [(&'a str, &'a str)];
    let site = "http://a.example {\n redir https://b.example{uri}\n}\n";
    let caddy: Files = &[
        ("/c/Caddyfile", "import s/*.caddy\n"),
        ("/c/s/a.caddy", site),
    ];
    let site = "server { listen 80; server_name a.example; \
                return 301 https://b.example$request_uri; }";
    let nginx: Files = &[("/n/nginx.conf", "http { include s/*; }"), ("/n/s/a", site)];
    let site = "<VirtualHost *:80>\nServerName a.example\n\
                Redirect permanent / https://b.example/\n</VirtualHost>";
    let apache: Files = &[
        ("/a/a.conf", "Listen 80\nInclude s/*.conf\n"),
        ("/a/s/a.conf", site),
    ];
    let site = "defaults\nmode http\nfrontend web\nbind :80\nacl known hdr(host) -f hosts\n\
                use_backend app if known\nbackend app\nserver s 127.0.0.1:1\n";
    let haproxy: Files = &[("/h/haproxy.cfg", site), ("/h/hosts", "a.example\n")];
    for import in [
        caddy::import_files(caddy),
        nginx::import_files(nginx),
        apache::import_files(apache),
        haproxy::import_files(haproxy),
    ] {
        let import = import.unwrap();
        assert!(import.text.contains("a.example"), "{}", import.text);
    }
    assert!(nginx::import_files(&[("n", "include n;")]).is_err());
    assert!(caddy::import_files(&[("c", "import c")]).is_err());
}
