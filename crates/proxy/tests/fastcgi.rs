//! Scripts through FastCGI, with a server that behaves as each test needs it.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    collections::HashMap,
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use common::{BIG, Proxy, get, plain_config, read_all, status};
use elisx_proxy::Limits;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, UnixListener},
    task::JoinSet,
    time::{Instant, sleep, timeout},
};

const SECRET: &str = "nobody may read this";
const END: [u8; 16] = [1, 3, 0, 1, 0, 8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

type Params = HashMap<String, String>;

/// What the server does with a request.
#[derive(Clone)]
enum Behaviour {
    /// Describes the request and its body.
    Describe,
    /// Sends these bytes and closes the connection.
    Raw(Vec<u8>),
    /// Sends these bytes, then nothing more. Notes when the connection ends.
    Hang(Vec<u8>),
    /// Sends these bytes again and again.
    Repeat(Vec<u8>),
    /// Sends back the body while it arrives.
    Echo,
}

fn record(kind: u8, content: &[u8]) -> Vec<u8> {
    let length = u16::try_from(content.len()).unwrap().to_be_bytes();
    let padding = 3;
    let head = [1, kind, 0, 1, length[0], length[1], padding, 0];
    [&head[..], content, &[0; 3]].concat()
}

fn output(text: &str) -> Vec<u8> {
    record(6, text.as_bytes())
}

fn complete(text: &str) -> Vec<u8> {
    [&output(text)[..], &END].concat()
}

async fn read_record(stream: &mut (impl AsyncRead + Unpin)) -> Option<(u8, Vec<u8>)> {
    let mut head = [0; 8];
    stream.read_exact(&mut head).await.ok()?;
    let length = usize::from(u16::from_be_bytes([head[4], head[5]]));
    let mut content = vec![0; length + usize::from(head[6])];
    stream.read_exact(&mut content).await.ok()?;
    content.truncate(length);
    Some((head[1], content))
}

fn pairs(mut data: &[u8]) -> Params {
    fn length(data: &mut &[u8]) -> usize {
        let (size, value) = match data[0] {
            short @ ..=127 => (1, u32::from(short)),
            _ => (
                4,
                u32::from_be_bytes(data[..4].try_into().unwrap()) & 0x7fff_ffff,
            ),
        };
        *data = &data[size..];
        usize::try_from(value).unwrap()
    }
    let mut params = Params::new();
    while !data.is_empty() {
        let (name, value) = (length(&mut data), length(&mut data));
        let text = |part: &[u8]| String::from_utf8(part.into()).unwrap();
        let old = params.insert(text(&data[..name]), text(&data[name..name + value]));
        assert_eq!(old, None, "parameter twice");
        data = &data[name + value..];
    }
    params
}

async fn answer(
    stream: impl AsyncRead + AsyncWrite,
    behaviour: Behaviour,
    seen: Arc<Mutex<Vec<Params>>>,
) -> Option<()> {
    let (mut input, mut out) = tokio::io::split(Box::pin(stream));
    let (kind, begin) = read_record(&mut input).await?;
    assert_eq!((kind, &begin[..]), (1, &[0, 1, 0, 0, 0, 0, 0, 0][..]));
    let mut params = Vec::new();
    loop {
        let (kind, content) = read_record(&mut input).await?;
        assert_eq!(kind, 4);
        if content.is_empty() {
            break;
        }
        params.extend(content);
    }
    let params = pairs(&params);
    seen.lock().unwrap().push(params.clone());

    match behaviour {
        Behaviour::Describe => {
            let mut size = 0;
            loop {
                let (kind, content) = read_record(&mut input).await?;
                assert_eq!(kind, 5);
                if content.is_empty() {
                    break;
                }
                size += content.len();
            }
            let mut lines: Vec<_> = params.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
            lines.sort();
            let head = "Content-Type: text/plain\r\nSet-Cookie: a=1\r\nSet-Cookie: b=2\r\n\
                        Connection: X-Internal\r\nX-Internal: secret\r\n\
                        X-Accel-Redirect: /secret\r\n\r\n";
            out.write_all(&record(7, b"PHP message")).await.ok()?;
            let text = format!("{head}{}body: {size} bytes\n", lines.concat());
            out.write_all(&complete(&text)).await.ok()?;
        }
        Behaviour::Raw(bytes) => {
            // Closing with unread data would be a reset, which is found more easily.
            if params["CONTENT_LENGTH"].is_empty() {
                read_record(&mut input).await?;
            }
            out.write_all(&bytes).await.ok()?;
        }
        Behaviour::Hang(bytes) => {
            out.write_all(&bytes).await.ok()?;
            while read_record(&mut input).await.is_some() {}
            seen.lock().unwrap().push(Params::new());
        }
        Behaviour::Repeat(bytes) => loop {
            out.write_all(&bytes).await.ok()?;
        },
        Behaviour::Echo => {
            out.write_all(&output("X: y\r\n\r\n")).await.ok()?;
            loop {
                let (_, content) = read_record(&mut input).await?;
                if content.is_empty() {
                    break;
                }
                for part in content.chunks(60_000) {
                    out.write_all(&record(6, part)).await.ok()?;
                }
            }
            out.write_all(&END).await.ok()?;
        }
    }
    Some(())
}

/// 3lisx with a site like 3lis.de: scripts below `/app/`, a single one in `/real/`.
struct Site {
    directory: PathBuf,
    proxy: Proxy,
    seen: Arc<Mutex<Vec<Params>>>,
    _server: JoinSet<()>,
}

impl Site {
    async fn start(name: &str, behaviour: Behaviour) -> Self {
        Self::with_limits(name, behaviour, Limits::default()).await
    }

    async fn with_limits(name: &str, behaviour: Behaviour, limits: Limits) -> Self {
        let id = std::process::id();
        let directory = std::env::temp_dir().join(format!("elisx-fcgi-{name}-{id}"));
        for folder in ["www/app/folder.php", "www/app/sub", "www/real", "private"] {
            fs::create_dir_all(directory.join(folder)).unwrap();
        }
        for file in [
            "www/app/a.php",
            "www/app/index.php",
            "www/app/.hidden.php",
            "www/app/picture.jpg",
            "www/app/folder.php/picture.jpg",
            "www/real/index.php",
            "www/real/other.php",
            "private/secret.php",
        ] {
            fs::write(directory.join(file), SECRET).unwrap();
        }
        fs::write(directory.join("www/app/sub/index.html"), "a page").unwrap();
        fs::write(directory.join("www/app/sub/index.php"), SECRET).unwrap();

        let socket = directory.join("php.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let seen = Arc::new(Mutex::default());
        let mut server = JoinSet::new();
        let log = Arc::clone(&seen);
        server.spawn(async move {
            let mut requests = JoinSet::new();
            while let Ok((stream, _)) = listener.accept().await {
                requests.spawn(answer(stream, behaviour.clone(), log.clone()));
            }
        });
        let config = config(&directory, &format!("\"fastcgi://{}\"", socket.display()));
        Self {
            proxy: Proxy::start(&config, limits),
            directory,
            seen,
            _server: server,
        }
    }

    fn asked(&self) -> usize {
        self.seen.lock().unwrap().len()
    }

    async fn post(&self, path: &str, size: usize) -> String {
        let body = "x".repeat(size);
        let request = format!(
            "POST {path} HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\
             Content-Type: text/x-test\r\nContent-Length: {size}\r\n\r\n{body}"
        );
        self.proxy.exchange(&request).await
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

fn config(directory: &std::path::Path, servers: &str) -> String {
    let www = directory.join("www");
    let routes = format!(
        "root = {www:?}\nindex = [\"index.html\", \"index.php\"]\n\
         [[site.route]]\npath = \"/app/\"\nending = \".php\"\nupstream = \"php\"\n\
         script_root = {www:?}\n\
         [[site.route]]\npath = \"/real/index.php\"\nexact = true\nupstream = \"php\"\n\
         script_root = {www:?}\n"
    );
    let upstream = format!("[[upstream]]\nname = \"php\"\nservers = [{servers}]\n[[site]]");
    plain_config(([127, 0, 0, 1], 1).into())
        .replace("upstream = \"app\"", &routes)
        .replace("[[site]]", &upstream)
}

#[tokio::test]
async fn scripts_get_the_request() {
    let site = Site::start("request", Behaviour::Describe).await;
    let port = site.proxy.addresses[0].port();
    let response = site
        .proxy
        .exchange(&format!(
            "GET /app/%61.php?x=1&y=%20 HTTP/1.1\r\nHost: example.com:{port}\r\n\
             Connection: close, X-Gone\r\nX-Gone: 1\r\nX-Two: a\r\nX-Two: b\r\n\
             Proxy: http://evil.example\r\nX_Real_IP: 1.2.3.4\r\nX-Real-IP: 1.2.3.4\r\n\
             Remote_Addr: 1.2.3.4\r\nRemote.User: 1.2.3.4\r\nX.Own.Name: 1.2.3.4\r\n\
             Authorization: Basic YQ==\r\nCookie: c=d\r\n\r\n"
        ))
        .await;

    assert_eq!(status(&response), "200", "{response}");
    let www = site.directory.join("www");
    for expected in [
        "REQUEST_METHOD=GET".to_owned(),
        "REQUEST_URI=/app/%61.php?x=1&y=%20".into(),
        "QUERY_STRING=x=1&y=%20".into(),
        "SCRIPT_NAME=/app/a.php".into(),
        format!("SCRIPT_FILENAME={}/app/a.php", www.display()),
        format!("DOCUMENT_ROOT={}", www.display()),
        "SERVER_NAME=example.com".into(),
        format!("SERVER_PORT={port}"),
        "REMOTE_ADDR=127.0.0.1".into(),
        "REDIRECT_STATUS=200".into(),
        format!("HTTP_HOST=example.com:{port}"),
        "HTTP_X_REAL_IP=127.0.0.1".into(),
        "HTTP_X_TWO=a, b".into(),
        "HTTP_AUTHORIZATION=Basic YQ==".into(),
        "HTTP_COOKIE=c=d".into(),
        "CONTENT_LENGTH=".into(),
        "body: 0 bytes".into(),
    ] {
        assert!(
            response.lines().any(|line| line == expected),
            "{expected}\n{response}"
        );
    }
    for forbidden in [
        "HTTP_PROXY",
        "evil",
        "1.2.3.4",
        "PATH_INFO",
        "X_GONE",
        "HTTPS=",
        "x-internal",
        "x-accel",
        "PHP message",
    ] {
        assert!(!response.contains(forbidden), "{forbidden}\n{response}");
    }
    assert!(response.contains("set-cookie: a=1\r\nset-cookie: b=2\r\n"));
}

#[tokio::test]
async fn bodies_need_a_length_and_respect_the_limit() {
    let site = Site::start("bodies", Behaviour::Describe).await;
    let response = site.post("/app/a.php", BIG).await;
    assert!(
        response.contains(&format!("body: {BIG} bytes")),
        "{response}"
    );
    assert!(response.contains(&format!("CONTENT_LENGTH={BIG}")));
    assert!(response.contains("CONTENT_TYPE=text/x-test"));

    let asked = site.asked();
    let chunked = "POST /app/a.php HTTP/1.1\r\nHost: example.com\r\n\
                   Transfer-Encoding: chunked\r\n\r\n1\r\nx\r\n0\r\n\r\n";
    assert_eq!(status(&site.proxy.exchange(chunked).await), "411");
    let large = format!(
        "POST /app/a.php HTTP/1.1\r\nHost: example.com\r\nContent-Length: {}\r\n\r\n",
        101 << 20
    );
    assert_eq!(status(&site.proxy.exchange(&large).await), "413");
    assert_eq!(site.asked(), asked);
}

/// `cgi.fix_pathinfo` of PHP would run `picture.jpg` for the first path.
#[tokio::test]
async fn only_existing_scripts_below_the_root_run() {
    let site = Site::start("paths", Behaviour::Describe).await;
    let app = site.directory.join("www/app");
    symlink(
        site.directory.join("private/secret.php"),
        app.join("link.php"),
    )
    .unwrap();
    symlink("../../private/secret.php", app.join("relative.php")).unwrap();
    symlink("../../private", app.join("outside")).unwrap();
    symlink("a.php", app.join("inside.php")).unwrap();
    fs::write(app.join(".hidden.php"), SECRET).unwrap();
    symlink(".hidden.php", app.join("alias.php")).unwrap();

    for path in [
        "/app/picture.jpg/x.php",
        "/app/picture.jpg%00.php",
        "/app/picture.jpg/.php",
        "/app/a.php/b.php",
        "/app/a.php/picture.jpg",
        "/app/a.php/",
        "/app/a.php/../../../private/secret.php",
        "/app/%2e%2e/%2e%2e/private/secret.php",
        "/app/..%2f..%2fprivate%2fsecret.php",
        "/app/..\\..\\private\\secret.php",
        "/app/a.php%0a",
        "/app/a.php;x",
        "/app/a%252ephp",
        "/app/link.php",
        "/app/relative.php",
        "/app/outside/secret.php",
        "/app/.hidden.php",
        "/app/alias.php",
        "/app/folder.php",
        "/app/folder.php/picture.jpg",
        "/app/missing.php",
        "/real/index.php/x",
        "/real/other.php",
    ] {
        for request in [get(path), get(path).replace("GET", "POST")] {
            let response = site.proxy.exchange(&request).await;
            let found = status(&response);
            assert!(["400", "404", "405"].contains(&found), "{path}: {response}");
            assert!(!response.contains(SECRET), "{path}");
        }
    }
    assert_eq!(site.asked(), 0);

    for path in [
        "/app/a.php",
        "/app/inside.php",
        "/real/index.php",
        "//app//a.php",
    ] {
        assert_eq!(status(&site.proxy.get(path).await), "200", "{path}");
    }
    assert_eq!(site.asked(), 4);
}

#[tokio::test]
async fn start_pages_can_be_scripts() {
    let site = Site::start("index", Behaviour::Describe).await;
    for (path, script) in [
        ("/app/?q=1", "/app/index.php"),
        ("/real/", "/real/index.php"),
    ] {
        let response = site.proxy.get(path).await;
        assert!(
            response.contains(&format!("SCRIPT_NAME={script}\n")),
            "{response}"
        );
        assert!(
            response.contains(&format!("REQUEST_URI={path}\n")),
            "{response}"
        );
    }
    let response = site.post("/app/", 5).await;
    assert!(response.contains("body: 5 bytes"), "{response}");
    assert_eq!(status(&site.proxy.get("/app").await), "307");

    // The page comes first in the list.
    let asked = site.asked();
    assert!(site.proxy.get("/app/sub/").await.ends_with("a page"));
    // No route runs this one.
    fs::write(site.directory.join("www/index.php"), SECRET).unwrap();
    let response = site.proxy.get("/").await;
    assert_eq!(status(&response), "404", "{response}");
    assert_eq!(site.asked(), asked);
}

#[tokio::test]
async fn status_and_length_of_scripts_count() {
    for (text, expected, body) in [
        ("Status: 404 Not Found\r\nX: y\r\n\r\ngone", "404", "gone"),
        ("Status: 201\nX: y\n\nnew", "201", "new"),
        ("Location: /x\r\n\r\n", "302", ""),
        ("Status: 301\r\nLocation: /x\r\n\r\n", "301", ""),
        ("Status: 204 No Content\r\n\r\nnot allowed", "204", ""),
        ("Content-Length: 2\r\n\r\nok and more", "200", "ok"),
        ("Content-Length: 0\r\n\r\nmore", "200", ""),
    ] {
        let site = Site::start("status", Behaviour::Raw(complete(text))).await;
        let response = site.proxy.get("/app/a.php").await;
        assert_eq!(status(&response), expected, "{text:?}");
        let (head, received) = response.split_once("\r\n\r\n").unwrap();
        assert!(!head.contains("\nstatus:"), "{head}");
        assert!(
            received.contains(body) && !received.contains("more"),
            "{response}"
        );
        assert!(!received.contains("not allowed"), "{response}");
    }
    let site = Site::start("head", Behaviour::Describe).await;
    let head = get("/app/a.php").replace("GET", "HEAD");
    let response = site.proxy.exchange(&head).await;
    assert_eq!(status(&response), "200");
    assert!(response.ends_with("\r\n\r\n"), "{response}");
}

#[tokio::test]
async fn broken_answers_give_502() {
    let many = "X: y\r\n".repeat(101) + "\r\n";
    let refused = [1, 3, 0, 1, 0, 8, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0];
    for bytes in [
        b"HTTP/1.1 200 OK\r\n\r\n".to_vec(),
        Vec::new(),
        END.to_vec(),
        refused.to_vec(),
        output("X: y\r\n"),
        complete("X: y\r\n"),
        complete("no header\r\n\r\n"),
        complete("X: a\0b\r\n\r\n"),
        complete("X: a\rInjected: 1\r\n\r\n"),
        complete("X y: a\r\n\r\n"),
        complete("Status: 99\r\n\r\n"),
        complete("Status: 101 Switching\r\n\r\n"),
        complete("Status: abc\r\n\r\n"),
        complete("Status: 200\r\nStatus: 404\r\n\r\n"),
        complete("Content-Length: 5x\r\n\r\n"),
        complete("Content-Length: -1\r\n\r\n"),
        complete("Content-Length: 1\r\nContent-Length: 2\r\n\r\n"),
        complete(&many),
        complete(&format!("X: {}", "y".repeat(65_000))).repeat(2),
    ] {
        let site = Site::start("broken", Behaviour::Raw(bytes.clone())).await;
        let response = site.proxy.get("/app/a.php").await;
        let text = String::from_utf8_lossy(&bytes[..bytes.len().min(60)]).into_owned();
        assert_eq!(status(&response), "502", "{text:?}");
        assert!(!response.to_lowercase().contains("injected"));
    }
    let endless = Site::start("endless", Behaviour::Repeat(output("X: y\r\n"))).await;
    assert_eq!(status(&endless.proxy.get("/app/a.php").await), "502");
}

#[tokio::test]
async fn cut_off_answers_are_recognised() {
    for end in [&b""[..], &END] {
        let short = output("Content-Length: 50\r\n\r\npart");
        let site = Site::start("short", Behaviour::Raw([&short[..], end].concat())).await;
        let response = site.proxy.get("/app/a.php").await;
        assert!(
            response.len() < 500 && !response.contains("\r\n\r\npart\n"),
            "{response}"
        );
        let (_, body) = response.split_once("\r\n\r\n").unwrap_or_default();
        assert!(body.is_empty() || body == "part", "{response}");
    }
    // Without a length, only the missing end of the chunks tells the client.
    let site = Site::start("cut", Behaviour::Raw(output("X: y\r\n\r\npart"))).await;
    let response = site.proxy.get("/app/a.php").await;
    assert!(!response.ends_with("0\r\n\r\n"), "{response}");
}

/// Otherwise all visitors would get the part.
#[tokio::test]
async fn cut_off_answers_are_not_cached() {
    let head = "Cache-Control: max-age=60\r\n";
    for (bytes, expected) in [
        (complete(&format!("{head}\r\nall")), 1),
        (output(&format!("{head}\r\npart")), 2),
        (
            complete(&format!("{head}Content-Length: 50\r\n\r\npart")),
            2,
        ),
    ] {
        let site = Site::start("cached", Behaviour::Raw(bytes)).await;
        let socket = format!("\"fastcgi://{}/php.sock\"", site.directory.display());
        let config = config(&site.directory, &socket);
        let config = config.replace("[[site]]\n", "[[site]]\ncache = true\n");
        let proxy = Proxy::start(&config, Limits::default());
        for _ in 0..2 {
            proxy.get("/app/a.php").await;
        }
        assert_eq!(site.asked(), expected);
    }
}

#[tokio::test]
async fn silent_scripts_do_not_block_for_ever() {
    let limits = || Limits {
        backend_response: Duration::from_millis(300),
        idle: Duration::from_millis(600),
        ..Limits::default()
    };
    for bytes in [Vec::new(), output("X: y\r\n")] {
        let site = Site::with_limits("silent", Behaviour::Hang(bytes), limits()).await;
        assert_eq!(status(&site.proxy.get("/app/a.php").await), "504");
    }
    // Messages for the log are no progress.
    let chatty = Behaviour::Repeat(record(7, b"notice"));
    let site = Site::with_limits("chatty", chatty, limits()).await;
    assert_eq!(status(&site.proxy.get("/app/a.php").await), "504");

    let part = Behaviour::Hang(output("X: y\r\n\r\npart"));
    let site = Site::with_limits("part", part, limits()).await;
    let start = Instant::now();
    let response = site.proxy.get("/app/a.php").await;
    assert!(response.contains("part") && !response.ends_with("0\r\n\r\n"));
    // A stalled connection gets five more seconds to say goodbye.
    assert!(start.elapsed() < Duration::from_secs(10));
}

/// Everything here shares one thread, so a server that keeps it busy would stop the others.
#[tokio::test]
async fn endless_messages_stop_neither_others_nor_last_for_ever() {
    let message = record(7, &[b'x'; 60_000]);
    let empty = [7, 6].map(|kind| record(kind, b"").repeat(5_000)).concat();
    for flood in [message, empty] {
        let after_headers = [output("X: y\r\n\r\npart"), flood.clone()].concat();
        for bytes in [flood, after_headers] {
            let site = Site::start("flood", Behaviour::Repeat(bytes)).await;
            let flooded = async {
                let answer = timeout(Duration::from_secs(20), site.proxy.get("/app/a.php"));
                answer.await.expect("the flood never ends")
            };
            let other = async {
                let answer = timeout(Duration::from_secs(5), site.proxy.get("/app/sub/"));
                answer.await.expect("others have to wait")
            };
            let (flooded, other) = tokio::join!(flooded, other);
            assert_eq!(status(&other), "200");
            assert!(!flooded.ends_with("0\r\n\r\n"), "looks complete");
            assert!(["502", "200"].contains(&status(&flooded)), "{flooded}");
        }
    }
}

/// With a script that stops reading while nobody takes its answer, as many do.
#[tokio::test(flavor = "multi_thread")]
async fn body_and_answer_flow_at_the_same_time() {
    let site = Site::start("echo", Behaviour::Echo).await;
    let (mut input, mut out) = site.proxy.connect().await.into_split();
    let head = format!(
        "POST /app/a.php HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\
         Content-Length: {BIG}\r\n\r\n"
    );
    let sending = async {
        out.write_all(head.as_bytes()).await.unwrap();
        out.write_all(&vec![b'#'; BIG]).await.unwrap();
    };
    let mut response = Vec::new();
    let reading = input.read_to_end(&mut response);
    let both = async { tokio::join!(sending, reading) };
    let (_, read) = timeout(Duration::from_secs(20), both).await.unwrap();
    read.unwrap();
    assert_eq!(response.iter().filter(|b| **b == b'#').count(), BIG);
}

#[tokio::test]
async fn script_may_answer_without_reading_the_body() {
    let early = Behaviour::Raw(complete("Status: 403\r\n\r\nno"));
    let site = Site::start("early", early).await;
    let mut stream = site.proxy.connect().await;
    let head =
        format!("POST /app/a.php HTTP/1.1\r\nHost: example.com\r\nContent-Length: {BIG}\r\n\r\n");
    stream.write_all(head.as_bytes()).await.unwrap();
    assert_eq!(status(&read_all(&mut stream).await), "403");
}

#[tokio::test]
async fn failed_servers_are_skipped() {
    let site = Site::start("failover", Behaviour::Describe).await;
    let closed = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let closed_address = closed.local_addr().unwrap();
    drop(closed);

    let working = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = working.local_addr().unwrap();
    let seen = site.seen.clone();
    let mut server = JoinSet::new();
    server.spawn(async move {
        while let Ok((stream, _)) = working.accept().await {
            answer(stream, Behaviour::Describe, seen.clone()).await;
        }
    });
    let servers = format!("\"fastcgi://{closed_address}\", \"fastcgi://{address}\"");
    let proxy = Proxy::start(&config(&site.directory, &servers), Limits::default());
    for _ in 0..4 {
        assert_eq!(status(&proxy.get("/app/a.php").await), "200");
    }
    assert_eq!(site.asked(), 4);
    let only = format!("\"fastcgi://{closed_address}\"");
    let proxy = Proxy::start(&config(&site.directory, &only), Limits::default());
    assert_eq!(status(&proxy.get("/app/a.php").await), "502");
}

/// Otherwise scripts would go on working for visitors who have left.
#[tokio::test]
async fn connection_ends_with_the_client() {
    let site = Site::start("leave", Behaviour::Hang(output("X: y\r\n\r\npart"))).await;
    let mut stream = site.proxy.connect().await;
    stream
        .write_all(get("/app/a.php").as_bytes())
        .await
        .unwrap();
    stream.read_exact(&mut [0; 12]).await.unwrap();
    assert_eq!(site.asked(), 1);
    drop(stream);
    let start = Instant::now();
    while site.asked() < 2 {
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "connection is still open"
        );
        sleep(Duration::from_millis(50)).await;
    }
}

#[tokio::test]
async fn php_gets_few_requests_at_a_time() {
    let mut site = Site::start("busy", Behaviour::Hang(Vec::new())).await;
    let servers = format!(
        "\"fastcgi://{}\"",
        site.directory.join("php.sock").display()
    );
    let limit = "name = \"php\"\nmax_requests = 1\nmax_waiting = 0";
    let config = config(&site.directory, &servers).replace("name = \"php\"", limit);
    site.proxy.activate(&config).unwrap();

    let mut held = site.proxy.connect().await;
    held.write_all(get("/app/a.php").as_bytes()).await.unwrap();
    while site.asked() == 0 {
        sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(status(&site.proxy.get("/app/a.php").await), "503");
    assert_eq!(status(&site.proxy.get("/app/picture.jpg").await), "200");
    assert_eq!(site.asked(), 1);
}

#[tokio::test]
async fn slow_upload_to_a_script_is_ended() {
    let limits = Limits {
        client_patience: Duration::from_millis(300),
        ..Limits::default()
    };
    let site = Site::with_limits("drip", Behaviour::Describe, limits).await;
    let request = "POST /app/a.php HTTP/1.1\r\nHost: example.com\r\nContent-Length: 9\r\n\r\nx";
    assert_eq!(status(&site.proxy.exchange(request).await), "408");
}
