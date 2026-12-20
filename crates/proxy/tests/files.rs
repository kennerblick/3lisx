//! Static files, above all what must not be served.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    fs,
    os::unix::{fs::symlink, net::UnixListener},
    path::PathBuf,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use common::{BIG, Backend, Proxy, get, plain_config, read_all, status};
use elisx_proxy::Limits;
use tokio::{io::AsyncWriteExt, task::JoinSet, time::timeout};

const SECRET: &str = "nobody may read this";

/// `public` is served, `private` next to it is not.
struct Site {
    directory: PathBuf,
    proxy: Proxy,
}

impl Site {
    fn start(name: &str) -> Self {
        let id = std::process::id();
        let directory = std::env::temp_dir().join(format!("elisx-files-{name}-{id}"));
        for folder in ["public/docs", "public/static", "public/.git", "private"] {
            fs::create_dir_all(directory.join(folder)).unwrap();
        }
        for (file, content) in [
            ("public/index.html", "start page"),
            ("public/docs/index.html", "documentation"),
            ("public/static/a.txt", "0123456789"),
            ("public/.git/config", SECRET),
            ("private/secret.txt", SECRET),
        ] {
            fs::write(directory.join(file), content).unwrap();
        }
        let root = format!("root = {:?}", directory.join("public"));
        let config = plain_config(([127, 0, 0, 1], 1).into()).replace("upstream = \"app\"", &root);
        Self {
            proxy: Proxy::start(&config, Limits::default()),
            directory,
        }
    }

    fn public(&self, name: &str) -> PathBuf {
        self.directory.join("public").join(name)
    }

    async fn ask(&self, method: &str, path: &str, headers: &str) -> String {
        let request = format!(
            "{method} {path} HTTP/1.1\r\nHost: example.com\r\n{headers}Connection: close\r\n\r\n"
        );
        self.proxy.exchange(&request).await
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn header<'a>(response: &'a str, name: &str) -> &'a str {
    let line = response.lines().find_map(|line| line.strip_prefix(name));
    line.and_then(|value| value.strip_prefix(": ")).unwrap()
}

fn body(response: &str) -> &str {
    response.split_once("\r\n\r\n").unwrap().1
}

#[tokio::test]
async fn files_and_indexes_are_served() {
    let site = Site::start("served");

    for (path, content) in [
        ("/", "start page"),
        ("/docs/", "documentation"),
        ("//static//%61.txt?v=1", "0123456789"),
    ] {
        let response = site.proxy.get(path).await;
        assert_eq!(status(&response), "200", "{path}");
        assert_eq!(body(&response), content);
    }

    let response = site.ask("HEAD", "/static/a.txt", "").await;
    assert_eq!(
        header(&response, "content-type"),
        "text/plain; charset=utf-8"
    );
    assert_eq!(header(&response, "content-length"), "10");
    assert_eq!(header(&response, "x-content-type-options"), "nosniff");
    assert_eq!(body(&response), "");
}

#[tokio::test]
async fn directory_without_slash_is_redirected() {
    let site = Site::start("redirect");
    let response = site.proxy.get("/docs?q=1").await;
    assert_eq!(status(&response), "307");
    assert_eq!(header(&response, "location"), "./docs/?q=1");

    fs::create_dir(site.public("evil.example")).unwrap();
    let response = site.proxy.get("//evil.example").await;
    assert_eq!(header(&response, "location"), "./evil.example/");
}

#[tokio::test]
async fn other_methods_are_refused() {
    let site = Site::start("methods");
    for method in ["POST", "PUT", "DELETE", "OPTIONS"] {
        let response = site.ask(method, "/", "").await;
        assert_eq!(status(&response), "405", "{method}");
        assert_eq!(header(&response, "allow"), "GET, HEAD");
    }
}

#[tokio::test]
async fn nothing_outside_is_served() {
    let site = Site::start("outside");
    let secret = site.directory.join("private/secret.txt");
    symlink(&secret, site.public("absolute.txt")).unwrap();
    symlink("../private/secret.txt", site.public("relative.txt")).unwrap();
    symlink("../private", site.public("folder")).unwrap();
    symlink("absolute.txt", site.public("twice.txt")).unwrap();
    symlink("loop", site.public("loop")).unwrap();
    symlink("static/a.txt", site.public("inside.txt")).unwrap();

    for path in [
        "/absolute.txt",
        "/relative.txt",
        "/folder/secret.txt",
        "/twice.txt",
        "/loop",
        "/../private/secret.txt",
        "/%2e%2e/private/secret.txt",
        "/..%2fprivate%2fsecret.txt",
        "/static/%2e%2e%2f%2e%2e/private/secret.txt",
        "/%252e%252e/private/secret.txt",
        "/..\\private\\secret.txt",
        "/%c0%ae%c0%ae/private/secret.txt",
        "/static/a.txt/../../../private/secret.txt",
        "/private/secret.txt",
        "/.git/config",
        "/%2egit/config",
        "/static/../.git/config",
    ] {
        let response = site.proxy.get(path).await;
        assert!(
            ["400", "404", "500"].contains(&status(&response)),
            "{path}: {response}"
        );
        assert!(!response.contains(SECRET), "{path}");
    }
    let absolute = format!("/{}", secret.display());
    assert_eq!(status(&site.proxy.get(&absolute).await), "404");

    assert_eq!(body(&site.proxy.get("/inside.txt").await), "0123456789");
}

/// The names are harmless, the files behind them are not.
#[tokio::test]
async fn links_do_not_give_secrets_another_name() {
    let site = Site::start("alias");
    for name in [".env", "config.php", "static/.env.gz"] {
        fs::write(site.public(name), SECRET.repeat(100)).unwrap();
    }
    let style = site.public("static/a.css");
    fs::write(&style, "a { color: red }".repeat(100)).unwrap();
    fs::create_dir(site.public("app")).unwrap();
    for (target, link) in [
        (".env", "public.txt"),
        ("public.txt", "twice.txt"),
        (".git", "folder"),
        ("config.php", "source.txt"),
        ("../config.php", "app/index.html"),
        (".env.gz", "static/a.css.gz"),
    ] {
        symlink(target, site.public(link)).unwrap();
    }
    for path in [
        "/public.txt",
        "/twice.txt",
        "/folder/config",
        "/source.txt",
        "/app/",
    ] {
        let response = site.proxy.get(path).await;
        assert_eq!(status(&response), "404", "{path}");
        assert!(!response.contains(SECRET), "{path}");
    }
    let response = site.ask("GET", "/static/a.css", "Accept-Encoding: gzip\r\n");
    let response = response.await;
    assert_eq!(status(&response), "200");
    assert!(!response.contains(SECRET), "{response}");

    // As Kubernetes delivers a ConfigMap.
    fs::create_dir(site.public("..2026_01_01")).unwrap();
    fs::write(site.public("..2026_01_01/page.html"), "page").unwrap();
    symlink("..2026_01_01", site.public("..data")).unwrap();
    symlink("..data/page.html", site.public("page.html")).unwrap();
    assert_eq!(body(&site.proxy.get("/page.html").await), "page");
    assert_eq!(status(&site.proxy.get("/..data/page.html").await), "404");
}

/// Somebody exchanges a file again and again, between its check and its use at some time.
#[tokio::test(flavor = "multi_thread")]
async fn exchanged_files_neither_block_nor_show_secrets() {
    let site = Site::start("exchange");
    fs::write(site.public(".env"), SECRET).unwrap();
    let pipe = site.public("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    let (name, new) = (site.public("changing.txt"), site.public("new"));
    symlink("static/a.txt", &name).unwrap();
    let is_done = Arc::new(AtomicBool::new(false));
    let exchange = std::thread::spawn({
        let is_done = is_done.clone();
        move || {
            for target in ["pipe", "static/a.txt", ".env", "static/a.txt"]
                .iter()
                .cycle()
            {
                symlink(target, &new).unwrap();
                fs::rename(&new, &name).unwrap();
                if is_done.load(Ordering::Relaxed) {
                    return;
                }
            }
        }
    });
    let mut served = 0;
    for _ in 0..2000 {
        let response = timeout(Duration::from_secs(5), site.proxy.get("/changing.txt"));
        let response = response.await.unwrap();
        assert!(!response.contains(SECRET), "{response}");
        match status(&response) {
            "200" => served += 1,
            // While names change all the time, `cap-std` sometimes opens the root instead.
            found => assert!(["404", "307"].contains(&found), "{response}"),
        }
    }
    is_done.store(true, Ordering::Relaxed);
    exchange.join().unwrap();
    assert!((1..2000).contains(&served), "nothing was exchanged");
}

#[tokio::test]
async fn unsuitable_names_give_404() {
    let site = Site::start("unsuitable");
    let pipe = site.public("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    fs::create_dir_all(site.public("static/index.html")).unwrap();
    let long = format!("/{}", "x".repeat(5000));
    let _socket = UnixListener::bind(site.public("socket")).unwrap();

    for path in [
        "/missing",
        "/static/a.txt/",
        "/static/a.txt/x",
        "/static%2fa.txt",
        "/pipe",
        "/socket",
        "/static/",
        &long,
    ] {
        let response = timeout(Duration::from_secs(5), site.proxy.get(path)).await;
        assert_eq!(status(&response.unwrap()), "404", "{path}");
    }
}

#[tokio::test]
async fn parts_and_known_versions() {
    let site = Site::start("parts");
    let full = site.proxy.get("/static/a.txt").await;
    let tag = header(&full, "etag");

    let range = format!("Range: bytes=2-4\r\nIf-Range: {tag}\r\n");
    let response = site.ask("GET", "/static/a.txt", &range).await;
    assert_eq!(status(&response), "206");
    assert_eq!(header(&response, "content-range"), "bytes 2-4/10");
    assert_eq!(body(&response), "234");

    let response = site
        .ask("GET", "/static/a.txt", "Range: bytes=10-\r\n")
        .await;
    assert_eq!(status(&response), "416");
    assert_eq!(header(&response, "content-range"), "bytes */10");

    let known = format!("If-None-Match: {tag}\r\n");
    let response = site.ask("GET", "/static/a.txt", &known).await;
    assert_eq!((status(&response), body(&response)), ("304", ""));

    fs::write(site.public("static/a.txt"), "changed").unwrap();
    let response = site.ask("GET", "/static/a.txt", &known).await;
    assert_eq!((status(&response), body(&response)), ("200", "changed"));
}

#[tokio::test]
async fn text_is_compressed_for_clients_that_accept_it() {
    let site = Site::start("compressed");
    let text = "a line of a style sheet\n".repeat(100);
    fs::write(site.public("static/a.css"), &text).unwrap();
    fs::write(site.public("static/a.png"), &text).unwrap();
    let ask = |path: &'static str, headers: &'static str| site.ask("GET", path, headers);
    let encoding = |response: &str| {
        let line = response
            .lines()
            .find_map(|l| l.strip_prefix("content-encoding: "));
        line.map(str::to_owned)
    };

    // Without compressing, the length is not known yet.
    let response = site
        .ask("HEAD", "/static/a.css", "Accept-Encoding: br\r\n")
        .await;
    assert_eq!(encoding(&response).as_deref(), Some("br"));
    assert!(!response.contains("content-length"), "{response}");

    let response = ask("/static/a.css", "Accept-Encoding: gzip, br\r\n").await;
    assert_eq!(encoding(&response).as_deref(), Some("br"));
    assert_eq!(header(&response, "vary"), "accept-encoding");
    let length: usize = header(&response, "content-length").parse().unwrap();
    assert!(length < text.len() / 10, "{length}");
    let tag = header(&response, "etag").to_owned();
    let known = format!("Accept-Encoding: br\r\nIf-None-Match: {tag}\r\n");
    assert_eq!(
        status(&site.ask("GET", "/static/a.css", &known).await),
        "304"
    );

    let response = ask("/static/a.css", "Accept-Encoding: gzip\r\n").await;
    assert_eq!(encoding(&response).as_deref(), Some("gzip"));
    assert_ne!(header(&response, "etag"), tag);

    for (path, headers) in [
        ("/static/a.css", ""),
        (
            "/static/a.css",
            "Accept-Encoding: br\r\nRange: bytes=0-3\r\n",
        ),
        ("/static/a.png", "Accept-Encoding: br\r\n"),
        ("/static/a.txt", "Accept-Encoding: br\r\n"),
    ] {
        assert_eq!(
            encoding(&ask(path, headers).await),
            None,
            "{path} {headers}"
        );
    }

    // A copy next to it is sent as it is, but not if it is older.
    fs::write(site.public("static/a.css.gz"), "stored copy").unwrap();
    let response = ask("/static/a.css", "Accept-Encoding: gzip\r\n").await;
    assert_eq!(body(&response), "stored copy");
    let copy = fs::metadata(site.public("static/a.css.gz")).unwrap();
    let later = copy.modified().unwrap() + Duration::from_secs(1);
    let original = fs::File::options()
        .write(true)
        .open(site.public("static/a.css"));
    original.unwrap().set_modified(later).unwrap();
    let response = ask("/static/a.css", "Accept-Encoding: gzip\r\n").await;
    assert_eq!(encoding(&response).as_deref(), Some("gzip"));
    assert_ne!(body(&response), "stored copy");
}

#[tokio::test]
async fn new_release_replaces_the_root() {
    let site = Site::start("release");
    for release in ["one", "two"] {
        fs::create_dir(site.directory.join(release)).unwrap();
        fs::write(site.directory.join(release).join("index.html"), release).unwrap();
    }
    let root = site.public("");
    fs::remove_dir_all(&root).unwrap();
    let root = root.parent().unwrap().join("public");

    for release in ["one", "two"] {
        let _ = fs::remove_file(&root);
        symlink(release, &root).unwrap();
        assert_eq!(body(&site.proxy.get("/").await), release);
    }
    fs::remove_file(&root).unwrap();
    assert_eq!(status(&site.proxy.get("/").await), "500");
}

#[tokio::test(flavor = "multi_thread")]
async fn large_files_arrive_complete_under_load() {
    let site = Site::start("large");
    let pattern: String = ('a'..='z').cycle().take(BIG).collect();
    fs::write(site.public("big.txt"), &pattern).unwrap();

    let site = Arc::new(site);
    let mut downloads = JoinSet::new();
    for _ in 0..16 {
        let site = site.clone();
        downloads.spawn(async move { site.proxy.get("/big.txt").await });
    }
    for response in downloads.join_all().await {
        assert!(body(&response) == pattern);
    }
}

#[tokio::test]
async fn file_that_becomes_shorter_ends_the_connection() {
    let site = Site::start("shorter");
    let big = site.public("big.txt");
    fs::write(&big, vec![b'x'; BIG]).unwrap();
    let mut stream = site.proxy.connect().await;
    stream.write_all(get("/big.txt").as_bytes()).await.unwrap();
    // Wait until the answer has begun and the network buffers are full.
    stream.readable().await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;

    fs::write(&big, "short").unwrap();

    let response = read_all(&mut stream).await;
    assert_eq!(header(&response, "content-length"), BIG.to_string());
    assert!(body(&response).len() < BIG);
}

#[tokio::test]
async fn source_code_is_never_delivered() {
    let site = Site::start("programs");
    for name in [
        "config.php",
        "a.PHP",
        "a.phtml",
        "config.php.bak",
        "config.php~",
        "static/b.php5",
    ] {
        fs::write(site.public(name), SECRET).unwrap();
    }
    for path in [
        "/config.php",
        "/config.%70hp",
        "/config%2ephp",
        "/a.PHP",
        "/a.phtml",
        "/config.php.bak",
        "/config.php~",
        "/static/b.php5",
        "/config.php/",
        "/config.php/x.css",
    ] {
        for method in ["GET", "HEAD"] {
            let response = site.ask(method, path, "").await;
            assert_eq!(status(&response), "404", "{method} {path}");
            assert!(!response.contains(SECRET), "{path}");
        }
    }
}

/// The routes of 3lis.de, with other programs than PHP, too.
#[tokio::test]
async fn programs_reach_their_backend_and_nothing_else_does() {
    let mut site = Site::start("endings");
    let backend = Backend::start().await;
    for folder in ["lernen", "docs", "portsentry"] {
        fs::create_dir_all(site.public(folder)).unwrap();
    }
    for name in [
        "wp-login.php",
        "a.cgi",
        "a.cgi.bak",
        "lernen/index.php",
        "docs/a.php",
        "docs/a.cgi",
    ] {
        fs::write(site.public(name), SECRET).unwrap();
    }
    let root = site.public("");
    let config = plain_config(backend.address).replace(
        "upstream = \"app\"",
        &format!(
            "root = {root:?}\n\
             [[site.route]]\npath = \"/\"\nending = \".php\"\nupstream = \"app\"\n\
             [[site.route]]\npath = \"/\"\nending = \".cgi\"\nupstream = \"app\"\n\
             [[site.route]]\npath = \"/docs\"\nroot = {root:?}\n\
             [[site.route]]\npath = \"/lernen/index.php\"\nexact = true\n\
             redirect = \"https://example.com/real\"\n"
        ),
    );
    site.proxy.activate(&config).unwrap();

    for path in [
        "/wp-login.php",
        "/WP-LOGIN.PHP",
        "/x.php/y",
        "/%61.cgi",
        "/lernen/index.php/x",
    ] {
        let before = backend.requests();
        assert_eq!(status(&site.proxy.get(path).await), "200", "{path}");
        assert_eq!(backend.requests(), before + 1, "{path}");
    }
    let asked = backend.requests();
    assert_eq!(status(&site.proxy.get("/lernen/index.php").await), "307");
    assert_eq!(body(&site.proxy.get("/static/a.txt").await), "0123456789");
    for path in [
        "/docs/a.php",
        "/docs/a.cgi",
        "/docs/A.CGI",
        "/a.cgi.bak",
        "/wp-login.php%2fx",
        "/wp-login%252ephp",
    ] {
        let response = site.proxy.get(path).await;
        assert!(
            ["400", "404"].contains(&status(&response)),
            "{path}: {response}"
        );
        assert!(!response.contains(SECRET), "{path}");
    }
    assert_eq!(backend.requests(), asked);
}
