#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

pub mod http2;
pub mod https;

use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::{Duration, SystemTime},
};

use elisx_config::Config;
use elisx_proxy::{Limits, Server};
use elisx_tls::{LoadedCertificates, check_certificates, system_roots};
use http_body_util::{BodyExt, Full};
use hyper::{
    Request, Response, body::Bytes, body::Incoming, server::conn::http1, service::service_fn,
};
use hyper_util::rt::TokioIo;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream, ToSocketAddrs},
    task::JoinSet,
    time::timeout,
};

pub const BIG: usize = 20 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(20);

/// A backend that describes each request in its response. Dropping it closes its
/// address and all connections at once.
pub struct Backend {
    pub address: SocketAddr,
    pub requests: Arc<AtomicUsize>,
    _task: JoinSet<()>,
}

impl Backend {
    pub async fn start() -> Self {
        Self::start_at("127.0.0.1:0").await
    }

    pub async fn start_at(address: impl ToSocketAddrs) -> Self {
        let socket = TcpListener::bind(address).await.unwrap();
        let address = socket.local_addr().unwrap();
        let requests = Arc::new(AtomicUsize::new(0));
        let counter = requests.clone();
        let mut task = JoinSet::new();
        task.spawn(async move {
            let mut connections = JoinSet::new();
            while let Ok((stream, _)) = socket.accept().await {
                let counter = counter.clone();
                let service = service_fn(move |request| {
                    counter.fetch_add(1, Ordering::SeqCst);
                    answer(request)
                });
                connections
                    .spawn(http1::Builder::new().serve_connection(TokioIo::new(stream), service));
            }
        });
        Self {
            address,
            requests,
            _task: task,
        }
    }

    pub fn requests(&self) -> usize {
        self.requests.load(Ordering::SeqCst)
    }
}

async fn answer(request: Request<Incoming>) -> Result<Response<Full<Bytes>>, Infallible> {
    let is_cacheable = request.uri().path().ends_with("/cacheable");
    match request.uri().path() {
        "/silent" => std::future::pending().await,
        "/slow" => tokio::time::sleep(Duration::from_millis(500)).await,
        "/big" => return Ok(Response::new(Full::from(vec![b'x'; BIG]))),
        path if path.ends_with("/page") => {
            let page = Response::builder().header("content-type", "text/html");
            return Ok(page.body(Full::from("<p>text</p>\n".repeat(500))).unwrap());
        }
        _ => {}
    }
    let mut text = format!("{} {}\n", request.method(), request.uri());
    for (name, value) in request.headers() {
        text += &format!("{name}: {}\n", value.to_str().unwrap());
    }
    let body = request.into_body().collect().await;
    text += &match body {
        Ok(body) => format!("body: {} bytes\n", body.to_bytes().len()),
        Err(_) => "body: broken\n".into(),
    };
    let response = Response::builder()
        .header("connection", "x-internal")
        .header("x-internal", "secret")
        .header("server", "backend");
    let response = match is_cacheable {
        true => response.header("cache-control", "max-age=60"),
        false => response,
    };
    Ok(response.body(Full::from(text)).unwrap())
}

/// Reads the certificates of a configuration as well.
pub fn load(config: &str) -> (Config, LoadedCertificates) {
    let config = elisx_config::parse(config).unwrap();
    let certificates = check_certificates(&config, &system_roots(), SystemTime::now()).0;
    (config, certificates)
}

/// A running 3lisx.
pub struct Proxy {
    pub addresses: Vec<SocketAddr>,
    server: Server,
}

impl Proxy {
    pub fn start(config: &str, limits: Limits) -> Self {
        let (config, certificates) = load(config);
        let server = Server::start(&config, &certificates, limits).unwrap();
        let addresses = server.addresses().unwrap();
        Self { addresses, server }
    }

    pub fn activate(&mut self, config: &str) -> Result<(), String> {
        let (config, certificates) = load(config);
        self.activate_loaded(&config, &certificates)
    }

    pub fn activate_loaded(
        &mut self,
        config: &Config,
        certificates: &LoadedCertificates,
    ) -> Result<(), String> {
        let result = self.server.activate(config, certificates);
        self.addresses = self.server.addresses().unwrap();
        result
    }

    /// Serves `example.com` over HTTP and forwards everything to the backend.
    pub fn plain(backend: SocketAddr, limits: Limits) -> Self {
        Self::start(&plain_config(backend), limits)
    }

    pub fn clear_cache(&self) {
        self.server.clear_cache();
    }

    pub fn reopen_logs(&self) {
        self.server.reopen_logs();
    }

    pub fn challenges(&self) -> &elisx_proxy::Challenges {
        self.server.challenges()
    }

    pub async fn connect(&self) -> TcpStream {
        TcpStream::connect(self.addresses[0]).await.unwrap()
    }

    /// Sends raw bytes and returns everything until the connection is closed.
    pub async fn exchange(&self, request: &str) -> String {
        let mut stream = self.connect().await;
        stream.write_all(request.as_bytes()).await.unwrap();
        read_all(&mut stream).await
    }

    pub async fn get(&self, path: &str) -> String {
        self.exchange(&get(path)).await
    }

    pub async fn stop(self) {
        timeout(PATIENCE, self.server.stop()).await.unwrap();
    }
}

pub fn get(path: &str) -> String {
    format!("GET {path} HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
}

pub fn plain_config(backend: SocketAddr) -> String {
    balanced_config(&[backend])
}

pub fn balanced_config(backends: &[SocketAddr]) -> String {
    let servers: Vec<_> = backends.iter().map(|b| format!("http://{b}")).collect();
    format!(
        r#"
        version = 1
        [[listener]]
        name = "http"
        address = "127.0.0.1:0"
        protocol = "http"
        [[upstream]]
        name = "app"
        servers = {servers:?}
        [[site]]
        hosts = ["example.com"]
        listeners = ["http"]
        [[site.route]]
        path = "/"
        upstream = "app"
        [[site.route]]
        path = "/old"
        redirect = "https://{{host}}/new{{uri}}"
        "#
    )
}

pub async fn read_all(stream: &mut TcpStream) -> String {
    let mut response = Vec::new();
    timeout(PATIENCE, stream.read_to_end(&mut response))
        .await
        .expect("connection stayed open")
        .unwrap_or_default();
    String::from_utf8_lossy(&response).into_owned()
}

pub fn status(response: &str) -> &str {
    response.split(' ').nth(1).unwrap_or("none")
}
