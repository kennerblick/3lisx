//! Tries to get around a login.
#![allow(clippy::unwrap_used)]

mod common;

use std::{
    convert::Infallible,
    fs,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use common::{Backend, Proxy, get, read_all, status};
use elisx_proxy::Limits;
use http_body_util::Full;
use hyper::{
    Request, Response, body::Bytes, body::Incoming, server::conn::http1, service::service_fn,
};
use hyper_util::rt::TokioIo;
use tokio::{io::AsyncWriteExt, net::TcpListener, task::JoinSet};

/// Lets requests with the cookie `session=kim` pass, like Authelia.
struct Auth {
    address: SocketAddr,
    /// The headers of all questions.
    questions: Arc<Mutex<Vec<String>>>,
    _task: JoinSet<()>,
}

impl Auth {
    async fn start() -> Self {
        let socket = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = socket.local_addr().unwrap();
        let questions = Arc::new(Mutex::new(Vec::new()));
        let log = questions.clone();
        let mut task = JoinSet::new();
        task.spawn(async move {
            let mut connections = JoinSet::new();
            while let Ok((stream, _)) = socket.accept().await {
                let log = log.clone();
                let service = service_fn(move |request| judge(request, log.clone()));
                connections
                    .spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
            }
        });
        Self {
            address,
            questions,
            _task: task,
        }
    }

    fn questions(&self) -> Vec<String> {
        self.questions.lock().unwrap().clone()
    }
}

async fn judge(
    request: Request<Incoming>,
    log: Arc<Mutex<Vec<String>>>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let mut question = format!("{} {}\n", request.method(), request.uri());
    for (name, value) in request.headers() {
        question += &format!("{name}: {}\n", value.to_str().unwrap());
    }
    log.lock().unwrap().push(question.clone());
    let cookie = |text: &str| question.contains(&format!("cookie: session={text}\n"));
    let response = Response::builder();
    let response = if cookie("kim") {
        response
            .header("remote-user", "kim")
            .header("remote-groups", "staff,admins")
            .header("x-secret", "not configured")
            .header("set-cookie", "session=kim; refreshed")
    } else if cookie("anonymous") || question.contains("x-office: yes\n") {
        response
    } else if cookie("stranger") {
        response.status(403)
    } else if cookie("moved") {
        // Authelia does this at its address for `forward-auth`.
        response
            .status(302)
            .header("location", "https://evil.example/")
    } else if cookie("broken") {
        response.status(500)
    } else if cookie("silent") {
        std::future::pending().await
    } else {
        response
            .status(401)
            .header("location", "https://evil.example/")
            .header("set-cookie", "session=new")
            .header("remote-user", "nobody")
    };
    Ok(response.body("secret of the login".into()).unwrap())
}

/// `/besucher`, `/api/visits`, `/files` and `/old` are protected, everything else of the site
/// is open. The second site protects everything but `/public`.
fn config(auth: SocketAddr, backend: SocketAddr, root: &str) -> String {
    format!(
        r#"
        version = 1
        [[listener]]
        name = "http"
        address = "127.0.0.1:0"
        protocol = "http"
        [[upstream]]
        name = "auth"
        servers = ["http://{auth}"]
        [[upstream]]
        name = "app"
        servers = ["http://{backend}"]
        [[login]]
        name = "auth"
        upstream = "auth"
        path = "/authz?x=1"
        timeout_seconds = 1
        headers = ["Remote-User", "Remote-Groups"]
        redirect = "https://auth.example.com/?rd={{url}}"
        [[login]]
        name = "plain"
        upstream = "auth"
        path = "/authz"
        [[site]]
        hosts = ["example.com"]
        listeners = ["http"]
        cache = true
        compress_backend = true
        [[site.route]]
        path = "/"
        upstream = "app"
        [[site.route]]
        path = "/besucher"
        login = "auth"
        upstream = "app"
        [[site.route]]
        path = "/api/visits"
        login = "auth"
        upstream = "app"
        [[site.route]]
        path = "/files"
        login = "auth"
        root = "{root}"
        [[site.route]]
        path = "/old"
        login = "auth"
        redirect = "https://{{host}}/new"
        [[site]]
        hosts = ["closed.example.com"]
        listeners = ["http"]
        login = "plain"
        [[site.route]]
        path = "/"
        upstream = "app"
        [[site.route]]
        path = "/public"
        public = true
        upstream = "app"
        "#
    )
}

async fn start() -> (Auth, Backend, Proxy) {
    let (auth, backend) = (Auth::start().await, Backend::start().await);
    let config = config(auth.address, backend.address, "/nowhere");
    let proxy = Proxy::start(&config, Limits::default());
    (auth, backend, proxy)
}

fn request(path: &str, headers: &str) -> String {
    get(path).replacen("\r\nConnection", &format!("\r\n{headers}Connection"), 1)
}

fn with_session(path: &str, session: &str) -> String {
    request(path, &format!("Cookie: session={session}\r\n"))
}

/// The story of a visitor of 3lis.de: sent to the login, then let in with a name.
#[tokio::test]
async fn visitor_logs_in() {
    let (_auth, backend, proxy) = start().await;
    let refused = proxy.get("/besucher/a?b=%20c&d=e").await;
    assert_eq!(status(&refused), "303", "{refused}");
    let page = "location: https://auth.example.com/\
        ?rd=http%3A%2F%2Fexample.com%2Fbesucher%2Fa%3Fb%3D%2520c%26d%3De\r\n";
    assert!(refused.contains(page), "{refused}");
    assert_eq!(backend.requests(), 0);

    let welcome = proxy.exchange(&with_session("/besucher/a", "kim")).await;
    assert_eq!(status(&welcome), "200");
    assert!(welcome.contains("remote-user: kim\n"), "{welcome}");
    assert!(welcome.contains("remote-groups: staff,admins\n"));
    assert!(welcome.contains("cache-control: private\r\n"));
    assert!(!welcome.contains("x-secret") && !welcome.contains("refreshed"));

    let stranger = proxy
        .exchange(&with_session("/besucher/a", "stranger"))
        .await;
    assert_eq!(status(&stranger), "403");
    assert!(!stranger.contains("location:"), "{stranger}");
    assert_eq!(backend.requests(), 1);
}

#[tokio::test]
async fn nothing_of_the_login_server_reaches_the_client() {
    let (_auth, _backend, proxy) = start().await;
    for (session, expected) in [
        ("none", "303"),
        ("moved", "303"),
        ("stranger", "403"),
        ("broken", "502"),
    ] {
        let answer = proxy.exchange(&with_session("/besucher/", session)).await;
        assert_eq!(status(&answer), expected, "{answer}");
        for hidden in ["evil.example", "secret", "set-cookie", "nobody"] {
            assert!(!answer.contains(hidden), "{hidden:?} in {answer}");
        }
    }
    let without_page = proxy
        .exchange(&get("/").replace("example.com", "closed.example.com"))
        .await;
    assert_eq!(status(&without_page), "401");
    assert!(!without_page.contains("location:"), "{without_page}");

    let head = get("/besucher/").replacen("GET", "HEAD", 1);
    let head = proxy.exchange(&head).await;
    assert_eq!(status(&head), "303");
    assert!(head.ends_with("\r\n\r\n"), "{head}");
}

/// The backend would read all of them as a path below `/besucher` or `/api/visits`, while
/// the route for `/` is open.
#[tokio::test]
async fn disguised_paths_do_not_lead_around_the_login() {
    let (_auth, backend, proxy) = start().await;
    for path in [
        "/besucher%2f",
        "/besucher%2Findex.html",
        "/besucher%5c",
        "/besucher\\index.html",
        "/besucher;/",
        "/besucher;x=1/index.html",
        "/besucher%3b/",
        "/besucher%252f",
        "/besucher%255cindex.html",
        "/besucher%25252f",
        "/besucher%253b/",
        "/%2562esucher/",
        "/api%2fvisits",
        "/api/visits;x",
        "/api;x/visits",
        "/x/../besucher/",
        "/x/%2e%2e/besucher/",
        "/x/%252e%252e/besucher/",
        "/x/..%2fbesucher/",
        "/x/..;/besucher/",
        "/x%2f..%2fbesucher/",
    ] {
        let answer = proxy.get(path).await;
        assert_eq!(status(&answer), "400", "{path}: {answer}");
        let websocket = request(
            path,
            "Upgrade: websocket\r\nSec-WebSocket-Version: 13\r\n\
             Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n",
        );
        let websocket = websocket.replace("Connection: close", "Connection: upgrade, close");
        assert_eq!(status(&proxy.exchange(&websocket).await), "400", "{path}");
    }
    for path in [
        "//besucher/",
        "/%62esucher/",
        "/besucher//x",
        "/besucher",
        "/old",
        "/files/a",
    ] {
        let answer = proxy.get(path).await;
        assert_eq!(status(&answer), "303", "{path}: {answer}");
    }
    assert_eq!(backend.requests(), 0);
    assert_eq!(status(&proxy.get("/besuchergruppe").await), "200");
}

/// Backends that do not distinguish upper and lower case, or leave out dots and spaces at the
/// end of a name, read these as protected paths. The route for `/` is open.
#[tokio::test]
async fn other_spellings_do_not_lead_around_the_login() {
    let (_auth, backend, proxy) = start().await;
    for path in [
        "/Besucher/",
        "/%42ESUCHER",
        "/besucher./",
        "/besucher../x",
        "/besucher%20/x",
        "/besucher.%20/",
        "/%20besucher/",
        "/api./visits",
        "/api/Visits%20.",
        "/besucher%ef%bc%8fx",
        "/besucher%e2%88%95x",
        "/%ef%bd%82esucher/",
        "/besucher%c0%afx",
        "/x/%ef%bc%8e%ef%bc%8e/besucher/",
        "/x/..%20/besucher/",
        "/Files/a.txt",
        "/OLD",
    ] {
        let answer = proxy.get(path).await;
        assert_eq!(status(&answer), "400", "{path}: {answer}");
    }
    assert_eq!(backend.requests(), 0);
    for path in [
        "/Wiki/Foo_Inc.",
        "/a%20",
        "/caf%e9",
        "/%c3%84",
        "/BesucherGruppe",
    ] {
        assert_eq!(status(&proxy.get(path).await), "200", "{path}");
    }

    let closed = |path: &str| get(path).replace("example.com", "closed.example.com");
    let refused = proxy.exchange(&closed("/Public/x")).await;
    assert_eq!(status(&refused), "401", "{refused}");
}

/// Neither the backend nor the site can allow caches to keep them.
#[tokio::test]
async fn protected_answers_are_private() {
    let (auth, backend) = (Auth::start().await, Backend::start().await);
    let config = config(auth.address, backend.address, "/nowhere");
    let public = config.replacen(
        "cache = true",
        "cache = true\n        headers = { \"Cache-Control\" = \"public, max-age=60\" }",
        1,
    );
    for (config, open) in [(&config, "max-age=60"), (&public, "public, max-age=60")] {
        let proxy = Proxy::start(config, Limits::default());
        for (path, expected) in [
            ("/cacheable", open),
            ("/besucher/cacheable", "max-age=60, private"),
        ] {
            let answer = proxy.exchange(&request(path, "X-Office: yes\r\n")).await;
            let expected = format!("cache-control: {expected}\r\n");
            assert!(answer.contains(&expected), "{expected} in {answer}");
        }
    }
}

#[tokio::test]
async fn login_learns_what_is_asked_for() {
    let (auth, backend, proxy) = start().await;
    let forged = "X-Forwarded-Method: GET\r\nX-Forwarded-Uri: /public\r\n\
        X_Forwarded_Uri: /public\r\nX-Original-URL: /public\r\nX-Forwarded-For: 6.6.6.6\r\n\
        Accept: text/html\r\nContent-Length: 5\r\nCookie: session=kim\r\n";
    let path = "/besucher//%61dmin?a=%20b";
    let post = request(path, forged).replacen("GET", "POST", 1) + "hello";
    let answer = proxy.exchange(&post).await;
    assert!(answer.contains(&format!("POST {path}\n")), "{answer}");
    assert!(answer.contains("body: 5 bytes"));
    assert_eq!(backend.requests(), 1);

    let question = auth.questions().remove(0);
    for expected in [
        "GET /authz?x=1\n",
        "host: example.com\n",
        "x-forwarded-host: example.com\n",
        "x-forwarded-proto: http\n",
        "x-forwarded-for: 127.0.0.1\n",
        "x-forwarded-method: POST\n",
        &format!("x-forwarded-uri: {path}\n"),
        "x-original-method: POST\n",
        &format!("x-original-url: http://example.com{path}\n"),
        "accept: text/html\n",
    ] {
        assert!(question.contains(expected), "{expected:?} in {question}");
    }
    for forged in ["/public", "6.6.6.6", "content-length: 5"] {
        assert!(!question.contains(forged), "{forged:?} in {question}");
    }
}

#[tokio::test]
async fn names_cannot_be_forged() {
    let (auth, _backend, proxy) = start().await;
    let forged = "Remote-User: root\r\nremote_user: root\r\nRemote-Groups: root\r\n\
        X-Original-URL: /root\r\n";
    // The login lets somebody pass without a name.
    let anonymous = format!("Cookie: session=anonymous\r\n{forged}");
    let protected = request("/besucher/", &anonymous);
    let open = request("/open", forged);
    let other_site = request("/public", forged).replace("example.com", "closed.example.com");
    for request in [protected, open, other_site] {
        let response = proxy.exchange(&request).await;
        assert_eq!(status(&response), "200", "{response}");
        assert!(!response.contains("root"), "{response}");
    }
    assert_eq!(auth.questions().len(), 1);

    // A client cannot have the headers of the login removed.
    let hidden = with_session("/besucher/", "kim")
        .replace("Connection: close", "Connection: close, remote-user");
    let response = proxy.exchange(&hidden).await;
    assert!(response.contains("remote-user: kim\n"), "{response}");
}

#[tokio::test]
async fn site_protects_all_routes_but_public_ones() {
    let (_auth, backend, proxy) = start().await;
    let closed = |path: &str| get(path).replace("example.com", "closed.example.com");
    for path in ["/", "/x", "/publicity"] {
        assert_eq!(
            status(&proxy.exchange(&closed(path)).await),
            "401",
            "{path}"
        );
    }
    for path in ["/public%2f..%2fx", "/public;/../x", "/public/../x"] {
        assert_eq!(
            status(&proxy.exchange(&closed(path)).await),
            "400",
            "{path}"
        );
    }
    assert_eq!(backend.requests(), 0);
    assert_eq!(status(&proxy.exchange(&closed("/public/x")).await), "200");
}

#[tokio::test]
async fn failing_login_lets_nobody_pass() {
    let (auth, backend, proxy) = start().await;
    for (session, expected) in [("broken", "502"), ("silent", "503")] {
        let answer = proxy.exchange(&with_session("/besucher/", session)).await;
        assert_eq!(status(&answer), expected, "{session}");
    }
    drop(auth);
    let answer = proxy.exchange(&with_session("/besucher/", "kim")).await;
    assert_eq!(status(&answer), "502");
    assert_eq!(backend.requests(), 0);
    assert_eq!(status(&proxy.get("/open").await), "200");
}

#[tokio::test]
async fn slow_login_server_gets_few_questions_and_blocks_nothing_else() {
    let (auth, backend) = (Auth::start().await, Backend::start().await);
    let config = config(auth.address, backend.address, "/nowhere");
    // One client gets half of it.
    let config = config.replace(
        "name = \"auth\"\n        servers",
        "name = \"auth\"\n        max_requests = 4\n        servers",
    );
    let proxy = Proxy::start(&config, Limits::default());
    let silent = with_session("/besucher/", "silent");
    let mut waiting = Vec::new();
    for _ in 0..8 {
        let mut stream = proxy.connect().await;
        stream.write_all(silent.as_bytes()).await.unwrap();
        waiting.push(stream);
    }
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(auth.questions().len(), 2);
    assert_eq!(status(&proxy.get("/open").await), "200");
    for mut stream in waiting {
        assert_eq!(status(&read_all(&mut stream).await), "503");
    }
    assert_eq!(backend.requests(), 1);
    let kim = proxy.exchange(&with_session("/besucher/", "kim")).await;
    assert_eq!(status(&kim), "200");
}

/// The backend allows caches to keep its answer, and the site has a cache. There is no
/// cookie, which would already prevent it.
#[tokio::test]
async fn protected_answers_are_not_cached() {
    let (_auth, backend, proxy) = start().await;
    let office = |path| request(path, "X-Office: yes\r\n");
    for (path, expected) in [
        ("/cacheable", 1),
        ("/cacheable", 1),
        ("/besucher/cacheable", 2),
        ("/besucher/cacheable", 3),
    ] {
        let answer = proxy.exchange(&office(path)).await;
        assert_eq!(status(&answer), "200");
        assert_eq!(backend.requests(), expected, "{path}");
    }
}

/// Its size could reveal what it contains (BREACH).
#[tokio::test]
async fn protected_answers_are_not_compressed() {
    let (_auth, _backend, proxy) = start().await;
    for (path, expected) in [("/page", true), ("/besucher/page", false)] {
        let request = request(path, "X-Office: yes\r\nAccept-Encoding: br\r\n");
        let answer = proxy.exchange(&request).await;
        assert_eq!(status(&answer), "200", "{path}");
        assert_eq!(answer.contains("content-encoding: br"), expected, "{path}");
    }
}

#[tokio::test]
async fn files_and_redirects_are_protected() {
    let root = std::env::temp_dir().join(format!("elisx-login-{}", std::process::id()));
    fs::create_dir_all(root.join("files")).unwrap();
    fs::write(root.join("files/a.txt"), "content").unwrap();
    let (auth, backend) = (Auth::start().await, Backend::start().await);
    let config = config(auth.address, backend.address, root.to_str().unwrap());
    let proxy = Proxy::start(&config, Limits::default());

    for path in ["/files/a.txt", "/old"] {
        let refused = proxy.get(path).await;
        assert_eq!(status(&refused), "303");
        assert!(!refused.contains("content\n") && !refused.contains("/new"));
    }
    let file = proxy.exchange(&with_session("/files/a.txt", "kim")).await;
    assert!(file.ends_with("content"), "{file}");
    assert!(file.contains("cache-control: private\r\n"));
    let redirect = proxy.exchange(&with_session("/old", "kim")).await;
    assert_eq!(status(&redirect), "307");
    fs::remove_dir_all(root).unwrap();
}
