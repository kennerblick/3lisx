use std::{net::SocketAddr, sync::Arc, time::Duration};

use elisx_tls::{client_config, system_roots};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{
    HeaderMap, Request, StatusCode,
    body::Bytes,
    client::conn::http1,
    header::{ACCEPT, ACCEPT_ENCODING, CONTENT_TYPE, HOST, HeaderValue, USER_AGENT},
};
use hyper_util::rt::TokioIo;
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpStream,
    task::JoinSet,
    time::timeout,
};
use tokio_rustls::{TlsConnector, rustls::pki_types::ServerName};
use url::{Host, Position, Url};

const PATIENCE: Duration = Duration::from_secs(10);
/// Larger pages are not searched for links.
const LARGEST_TEXT: usize = 2 << 20;
pub const AGENT: &str = "3lisx-survey";

pub struct Page {
    pub url: Url,
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// Only for text.
    pub text: Option<String>,
}

pub struct Client {
    tls: TlsConnector,
}

impl Client {
    /// Speaks TLS 1.3 only, like 3lisx itself.
    pub fn new() -> Result<Self, String> {
        let tls = client_config(system_roots()).map_err(|e| e.to_string())?;
        Ok(Self {
            tls: TlsConnector::from(Arc::new(tls)),
        })
    }

    pub async fn get(&self, url: &Url) -> Result<Page, String> {
        self.get_at(url, None).await
    }

    /// Connects to `at` instead of the host of the address, if given.
    pub async fn get_at(&self, url: &Url, at: Option<SocketAddr>) -> Result<Page, String> {
        match timeout(PATIENCE, self.ask(url, at)).await {
            Ok(page) => page,
            Err(_) => Err("no answer in time".into()),
        }
    }

    async fn ask(&self, url: &Url, at: Option<SocketAddr>) -> Result<Page, String> {
        let host = url.host_str().ok_or("address without host")?;
        let port = url.port_or_known_default().ok_or("address without port")?;
        let stream = match at {
            Some(at) => TcpStream::connect(at).await,
            None => TcpStream::connect(format!("{host}:{port}")).await,
        };
        let stream = stream.map_err(|e| e.to_string())?;
        if url.scheme() == "http" {
            return request(stream, url).await;
        }
        let name = match url.host() {
            Some(Host::Domain(name)) => ServerName::try_from(name.to_owned()),
            Some(Host::Ipv4(address)) => Ok(ServerName::from(std::net::IpAddr::V4(address))),
            Some(Host::Ipv6(address)) => Ok(ServerName::from(std::net::IpAddr::V6(address))),
            None => return Err("address without host".into()),
        };
        let name = name.map_err(|e| e.to_string())?;
        let stream = self.tls.connect(name, stream).await;
        request(stream.map_err(|e| e.to_string())?, url).await
    }
}

async fn request(
    stream: impl AsyncRead + AsyncWrite + Unpin + Send + 'static,
    url: &Url,
) -> Result<Page, String> {
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|e| e.to_string())?;
    let mut task = JoinSet::new();
    task.spawn(connection);

    let target = &url[Position::BeforePath..Position::AfterQuery];
    let mut request = Request::get(target)
        .body(Empty::<Bytes>::new())
        .map_err(|e| e.to_string())?;
    let host = &url[Position::BeforeHost..Position::AfterPort];
    let headers = request.headers_mut();
    headers.insert(
        HOST,
        HeaderValue::from_str(host).map_err(|e| e.to_string())?,
    );
    headers.insert(USER_AGENT, HeaderValue::from_static(AGENT));
    headers.insert(ACCEPT, HeaderValue::from_static("text/html, */*;q=0.5"));
    // Plain text is easier to search for links.
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("identity"));

    let response = sender.send_request(request).await;
    let (head, body) = response.map_err(|e| e.to_string())?.into_parts();
    let is_text = head
        .headers
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|kind| kind.starts_with("text/"));
    let text = match is_text {
        true => Limited::new(body, LARGEST_TEXT)
            .collect()
            .await
            .ok()
            .map(|body| String::from_utf8_lossy(&body.to_bytes()).into_owned()),
        false => None,
    };
    Ok(Page {
        url: url.clone(),
        status: head.status,
        headers: head.headers,
        text,
    })
}
