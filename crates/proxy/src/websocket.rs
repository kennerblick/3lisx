use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Version,
    body::Body,
    header::{CONNECTION, HeaderValue, SEC_WEBSOCKET_KEY, UPGRADE},
    upgrade::OnUpgrade,
};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, Result, split};

use crate::{activity::Activity, backend::Slot};

const WEBSOCKET: &str = "websocket";
const BUFFER: usize = 16 * 1024;

/// Whether a client wants to switch to WebSocket. Other protocols are not
/// supported, their requests are treated as ordinary ones.
pub fn is_requested<B: Body>(request: &Request<B>) -> bool {
    *request.method() == Method::GET
        && request.version() == Version::HTTP_11
        && request.body().is_end_stream()
        && request.headers().contains_key(SEC_WEBSOCKET_KEY)
        && wants_upgrade(request.headers())
        && names_websocket(request.headers())
}

/// Whether a backend agrees.
pub fn is_accepted<B>(response: &Response<B>) -> bool {
    response.status() == StatusCode::SWITCHING_PROTOCOLS && names_websocket(response.headers())
}

/// Sets the headers for the switch, which are otherwise never passed on.
pub fn announce(headers: &mut HeaderMap) {
    headers.insert(CONNECTION, HeaderValue::from_static("upgrade"));
    headers.insert(UPGRADE, HeaderValue::from_static(WEBSOCKET));
}

fn wants_upgrade(headers: &HeaderMap) -> bool {
    headers
        .get_all(CONNECTION)
        .iter()
        .flat_map(|value| value.as_bytes().split(|b| *b == b','))
        .any(|option| option.trim_ascii().eq_ignore_ascii_case(b"upgrade"))
}

fn names_websocket(headers: &HeaderMap) -> bool {
    let mut values = headers.get_all(UPGRADE).iter();
    let first = values.next();
    let is_websocket =
        first.is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(WEBSOCKET.as_bytes()));
    is_websocket && values.next().is_none()
}

/// Both sides of a WebSocket connection. Messages are passed on unread.
pub struct Tunnel {
    pub client: OnUpgrade,
    pub backend: OnUpgrade,
    /// The backend is busy with it.
    pub slot: Option<Slot>,
}

impl Tunnel {
    /// Runs until both sides are finished or one of them fails.
    pub async fn run(self, activity: &Activity) {
        let Self {
            client,
            backend,
            slot: _slot,
        } = self;
        let (Ok(client), Ok(backend)) = tokio::join!(client, backend) else {
            return;
        };
        let (from_client, to_client) = split(TokioIo::new(client));
        let (from_backend, to_backend) = split(TokioIo::new(backend));
        let _ = tokio::try_join!(
            copy(from_client, to_backend, activity),
            copy(from_backend, to_client, activity),
        );
    }
}

async fn copy(
    mut from: impl AsyncRead + Unpin,
    mut to: impl AsyncWrite + Unpin,
    activity: &Activity,
) -> Result<()> {
    let mut buffer = vec![0; BUFFER];
    loop {
        let length = from.read(&mut buffer).await?;
        if length == 0 {
            return to.shutdown().await;
        }
        to.write_all(&buffer[..length]).await?;
        to.flush().await?;
        activity.touch();
    }
}

#[cfg(test)]
mod tests {
    use http_body_util::{Empty, Full};
    use hyper::body::Bytes;

    use super::*;

    fn request(method: &str, headers: &[(&str, &str)]) -> Request<Empty<Bytes>> {
        let mut request = Request::builder().method(method);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.body(Empty::new()).unwrap()
    }

    #[test]
    fn only_websocket_is_recognised() {
        let key = ("sec-websocket-key", "x");
        let upgrade = ("upgrade", "WebSocket");
        let connection = ("connection", "keep-alive, Upgrade");
        assert!(is_requested(&request("GET", &[key, upgrade, connection])));

        for (method, headers) in [
            ("POST", &[key, upgrade, connection][..]),
            ("GET", &[upgrade, connection]),
            ("GET", &[key, connection]),
            ("GET", &[key, upgrade]),
            ("GET", &[key, upgrade, ("connection", "close")]),
            ("GET", &[key, ("upgrade", "h2c"), connection]),
            ("GET", &[key, ("upgrade", "websocket, h2c"), connection]),
            ("GET", &[key, upgrade, ("upgrade", "h2c"), connection]),
        ] {
            assert!(!is_requested(&request(method, headers)), "{headers:?}");
        }
        let with_body =
            request("GET", &[key, upgrade, connection]).map(|_| Full::<Bytes>::from("body"));
        assert!(!is_requested(&with_body));
    }
}
