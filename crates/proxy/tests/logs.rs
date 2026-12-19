//! What real requests leave in the files of `[[log]]`.
#![allow(clippy::unwrap_used)]

mod common;

use std::{fs, path::PathBuf, time::Duration};

use common::{Backend, Proxy, get, https::Https, plain_config, read_all, status};
use elisx_proxy::Limits;
use serde_json::Value;
use tokio::time::sleep;

struct Directory(PathBuf);

impl Directory {
    fn new(name: &str) -> Self {
        let name = format!("elisx-logs-{name}-{}", std::process::id());
        let directory = std::env::temp_dir().join(name);
        fs::create_dir(&directory).unwrap();
        Self(directory)
    }

    /// A `[[log]]` with a file of the same name as its format.
    fn log(&self, format: &str, more: &str) -> String {
        let file = self.0.join(format!("{format}.log"));
        format!("[[log]]\nformat = \"{format}\"\nfile = {file:?}\n{more}\n")
    }

    fn all(&self) -> String {
        ["json", "combined", "errors"]
            .map(|format| self.log(format, ""))
            .concat()
    }

    fn read(&self, format: &str) -> String {
        fs::read_to_string(self.0.join(format!("{format}.log"))).unwrap()
    }

    fn json(&self) -> Vec<Value> {
        let text = self.read("json");
        text.lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[tokio::test]
async fn requests_appear_in_every_format() {
    let backend = Backend::start().await;
    let directory = Directory::new("formats");
    let config = plain_config(backend.address) + &directory.all();
    let proxy = Proxy::start(&config, Limits::default());

    let request = "GET /a?id=1'union&password=geheim HTTP/1.1\r\nHost: example.com\r\n\
        User-Agent: \"curl\"\r\nReferer: https://b.example/?token=geheim\r\n\
        Connection: close\r\n\r\n";
    assert_eq!(status(&proxy.exchange(request).await), "200");
    let unknown = get("/").replace("example.com", "other.example");
    assert_eq!(status(&proxy.exchange(&unknown).await), "421");
    proxy.stop().await;

    let json = directory.json();
    assert_eq!(json.len(), 2);
    assert_eq!(json[0]["query"], "id=1'union&password=***");
    assert_eq!(json[0]["user_agent"], "\"curl\"");
    assert_eq!(json[0]["referer"], "https://b.example/?token=***");
    assert_eq!(json[0]["client"], "127.0.0.1");
    assert_eq!(json[1]["error"], "unknown host");
    let combined = directory.read("combined");
    assert_eq!(combined.lines().count(), 2);
    assert!(
        combined.contains("\"GET /a?id=1'union&password=*** HTTP/1.1\" 200 "),
        "{combined}"
    );
    assert!(combined.contains("\"https://b.example/?token=***\" \"\\x22curl\\x22\"\n"));
    assert!(!directory.read("json").contains("geheim") && !combined.contains("geheim"));
    assert_eq!(directory.read("errors"), "");
}

#[tokio::test]
async fn logs_and_queries_belong_to_sites() {
    let backend = Backend::start().await;
    let directory = Directory::new("sites");
    let second = "[[site]]\nhosts = [\"*.b.example\"]\nlisteners = [\"http\"]\nlog_query = false\n\
        [[site.route]]\npath = \"/\"\nupstream = \"app\"\n";
    let config = plain_config(backend.address)
        + second
        + &directory.log("json", "")
        + &directory.log("combined", "hosts = [\"a.b.example\"]");
    let proxy = Proxy::start(&config, Limits::default());

    for host in [
        "example.com",
        "a.b.example",
        "c.b.example",
        "unknown.example",
    ] {
        proxy
            .exchange(&get("/?x=1").replace("example.com", host))
            .await;
    }
    proxy.stop().await;

    let queries: Vec<Value> = directory
        .json()
        .iter()
        .map(|line| line["query"].clone())
        .collect();
    assert_eq!(
        queries,
        ["x=1".into(), Value::Null, Value::Null, "x=1".into()]
    );
    let combined = directory.read("combined");
    assert_eq!(combined.lines().count(), 1, "{combined}");
    assert!(combined.contains("\"GET / HTTP/1.1\""), "{combined}");
}

#[tokio::test]
async fn limited_requests_name_the_client() {
    let backend = Backend::start().await;
    let directory = Directory::new("limited");
    let config = plain_config(backend.address).replace(
        "[[site]]",
        "[[site]]\nlimit = { requests_per_second = 1, burst = 1 }",
    ) + &directory.all();
    let proxy = Proxy::start(&config, Limits::default());

    assert_eq!(status(&proxy.get("/").await), "200");
    assert_eq!(status(&proxy.get("/client:%20192.0.2.9").await), "429");
    proxy.stop().await;

    let errors = directory.read("errors");
    assert_eq!(errors.lines().count(), 1, "{errors}");
    let end = "limiting requests, excess: 1.000 by zone \"example.com\", client: 127.0.0.1\n";
    assert!(errors.ends_with(end), "{errors}");
    assert!(directory.read("combined").contains(" HTTP/1.1\" 429 "));
    assert_eq!(
        directory.json()[1]["error"],
        "too many requests from this client"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn failed_handshakes_name_the_client() {
    let backend = Backend::start().await;
    let directory = Directory::new("handshakes");
    let limits = Limits {
        tls_handshake: Duration::from_millis(300),
        ..Limits::default()
    };
    let mut https = Https::start(backend.address, limits);
    let config = https.config.clone() + &directory.all();
    https.proxy.activate(&config).unwrap();

    // Not TLS at all, a version that is too old, and a host without a certificate.
    https.proxy.exchange("GET / HTTP/1.1\r\n\r\n").await;
    assert!(
        !https
            .curl("a.example", "a.example", &["--tls-max", "1.2"])
            .await
            .0
    );
    assert!(
        !https
            .curl("c.example", "a.example", &["--insecure"])
            .await
            .0
    );
    // Left at once, and silent until the end: browsers do that as well.
    drop(https.proxy.connect().await);
    read_all(&mut https.proxy.connect().await).await;
    let (success, _) = https.curl("a.example", "a.example", &[]).await;
    assert!(success);
    for _ in 0..500 {
        if directory.json().len() >= 6 && directory.read("errors").lines().count() >= 3 {
            break;
        }
        sleep(Duration::from_millis(10)).await;
    }

    let json = directory.json();
    let failed = json
        .iter()
        .filter(|line| line["event"] == "tls handshake failed");
    let failed: Vec<_> = failed.collect();
    assert_eq!(failed.len(), 5, "{json:#?}");
    for line in &failed {
        assert_eq!(line["client"], "127.0.0.1");
        assert_eq!(line["listener"], "https");
        assert_ne!(line["detail"], "");
    }
    let request = json.iter().find(|line| line["path"] == "/path").unwrap();
    assert_eq!(request["tls"], "TLSv1_3");
    assert_ne!(request["group"], "unknown");

    let errors = directory.read("errors");
    assert_eq!(errors.lines().count(), 3, "{errors}");
    for line in errors.lines() {
        assert!(
            line.contains("SSL_do_handshake() failed (SSL: error:SSL routines::"),
            "{line}"
        );
        assert!(line.ends_with("client: 127.0.0.1"), "{line}");
    }
}

#[tokio::test]
async fn files_are_opened_again_and_survive_a_reload() {
    let backend = Backend::start().await;
    let directory = Directory::new("rotated");
    let config = plain_config(backend.address) + &directory.log("combined", "");
    let mut proxy = Proxy::start(&config, Limits::default());
    let (file, old) = (
        directory.0.join("combined.log"),
        directory.0.join("old.log"),
    );

    proxy.get("/1").await;
    proxy.activate(&config).unwrap();
    proxy.get("/2").await;
    sleep(Duration::from_millis(200)).await;
    fs::rename(&file, &old).unwrap();
    proxy.reopen_logs();
    proxy.get("/3").await;
    let broken = config.replace("combined.log", "missing/combined.log");
    assert!(
        proxy
            .activate(&broken)
            .unwrap_err()
            .contains("cannot open the log")
    );
    proxy.get("/4").await;
    proxy.stop().await;

    assert_eq!(fs::read_to_string(old).unwrap().lines().count(), 2);
    assert_eq!(directory.read("combined").lines().count(), 2);
}

#[cfg(unix)]
#[tokio::test]
async fn special_files_are_refused() {
    let backend = Backend::start().await;
    let directory = Directory::new("special");
    let link = directory.0.join("json.log");
    std::os::unix::fs::symlink("/dev/full", &link).unwrap();
    let mut proxy = Proxy::plain(backend.address, Limits::default());
    let config = plain_config(backend.address) + &directory.log("json", "");
    assert!(
        proxy
            .activate(&config)
            .unwrap_err()
            .contains("not a regular file")
    );
    assert_eq!(status(&proxy.get("/").await), "200");
}
