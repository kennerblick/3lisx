use std::{
    error::Error,
    fs,
    io::{self, ErrorKind},
    os::unix::fs::MetadataExt,
    path::Path,
};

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
    let stream = connect(&path)
        .await
        .map_err(|e| format!("cannot reach 3lisx at {path:?}: {e}"))?;
    talk(stream, request).await.map_err(|e| {
        format!(
            "no answer from 3lisx, which only listens to root, its own user and elisx-admin: {e}"
        )
    })
}

/// Makes sure that nobody else answers in place of 3lisx.
async fn connect(path: &Path) -> io::Result<UnixStream> {
    let refuse = |reason| Err(io::Error::new(ErrorKind::PermissionDenied, reason));
    let directory = fs::symlink_metadata(path.parent().unwrap_or(Path::new("/")))?;
    if !directory.is_dir() || directory.mode() & 0o022 != 0 {
        return refuse("other users can replace it");
    }
    let stream = UnixStream::connect(path).await?;
    let server = stream.peer_cred()?.uid();
    if server != directory.uid() && server != 0 {
        return refuse("it belongs to another program");
    }
    Ok(stream)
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
