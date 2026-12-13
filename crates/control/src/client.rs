use std::error::Error;

use http_body_util::BodyExt;
use hyper::{
    Request, Response,
    client::conn::http1::handshake,
    header::{HOST, HeaderValue},
};
use hyper_util::rt::TokioIo;
use tokio::net::UnixStream;

/// Asks the running 3lisx.
pub async fn ask(request: Request<String>) -> Result<Response<String>, String> {
    let path = crate::socket_path();
    let stream = UnixStream::connect(&path)
        .await
        .map_err(|e| format!("cannot reach 3lisx at {path:?}: {e}"))?;
    talk(stream, request)
        .await
        .map_err(|e| format!("no answer from 3lisx: {e}"))
}

async fn talk(
    stream: UnixStream,
    mut request: Request<String>,
) -> Result<Response<String>, Box<dyn Error + Send + Sync>> {
    let host = HeaderValue::from_static("3lisx");
    request.headers_mut().insert(HOST, host);
    let (mut sender, connection) = handshake(TokioIo::new(stream)).await?;
    tokio::spawn(connection);
    let (head, body) = sender.send_request(request).await?.into_parts();
    let body = body.collect().await?.to_bytes();
    Ok(Response::from_parts(head, String::from_utf8(body.into())?))
}
