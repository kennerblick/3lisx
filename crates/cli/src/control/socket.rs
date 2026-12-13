use std::{
    convert::Infallible,
    env, fs,
    io::{self, ErrorKind},
    os::unix::{fs::PermissionsExt, net},
    path::{Path, PathBuf},
    time::Duration,
};

use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::{
    Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    client, server,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::{
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{sleep, timeout},
};

use super::{Question, error};

const DEFAULT_RUNTIME: &str = "/run/3lisx";
const CONNECTIONS: usize = 16;
const PATIENCE: Duration = Duration::from_secs(30);
const LARGEST_CONFIGURATION: usize = 1024 * 1024;

/// systemd names the directory of a service in `RUNTIME_DIRECTORY`.
fn path() -> PathBuf {
    let directory = env::var_os("RUNTIME_DIRECTORY").unwrap_or_else(|| DEFAULT_RUNTIME.into());
    Path::new(&directory).join("control.sock")
}

pub fn listen() -> io::Result<UnixListener> {
    let path = path();
    let describe = |e: io::Error| io::Error::other(format!("{path:?}: {e}"));
    match net::UnixStream::connect(&path) {
        Ok(_) => return Err(describe(io::Error::other("used by another process"))),
        // Left over from a process that ended.
        Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
            fs::remove_file(&path).map_err(describe)?;
        }
        Err(_) => {}
    }
    let listener = UnixListener::bind(&path).map_err(describe)?;
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(describe)?;
    Ok(listener)
}

pub async fn serve(listener: UnixListener, questions: mpsc::Sender<Question>) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept(), if connections.len() < CONNECTIONS => match accepted {
                Ok((stream, _)) => {
                    connections.spawn(timeout(PATIENCE, serve_one(stream, questions.clone())));
                }
                // Most likely too many open files.
                Err(_) => sleep(Duration::from_millis(100)).await,
            }
        }
    }
}

async fn serve_one(stream: UnixStream, questions: mpsc::Sender<Question>) {
    let service = service_fn(async |request| {
        let response = forward(request, &questions).await.unwrap_or_else(|e| e);
        Ok::<_, Infallible>(response.map(|text| Full::new(Bytes::from(text))))
    });
    let _ = server::conn::http1::Builder::new()
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), service)
        .await;
}

/// Hands a complete request to the process and waits for its answer.
async fn forward(
    request: Request<Incoming>,
    questions: &mpsc::Sender<Question>,
) -> Result<Response<String>, Response<String>> {
    let (head, body) = request.into_parts();
    let body = Limited::new(body, LARGEST_CONFIGURATION).collect().await;
    let body = body.map_err(|e| match e.is::<LengthLimitError>() {
        true => error(StatusCode::PAYLOAD_TOO_LARGE, "more than 1 MiB"),
        false => error(StatusCode::BAD_REQUEST, "incomplete body"),
    })?;
    let text = String::from_utf8(body.to_bytes().into())
        .map_err(|_| error(StatusCode::BAD_REQUEST, "not UTF-8"))?;
    let (reply, answer) = oneshot::channel();
    let question = Question {
        request: Request::from_parts(head, text),
        reply,
    };
    let stopping = || error(StatusCode::SERVICE_UNAVAILABLE, "3lisx is stopping");
    questions.send(question).await.map_err(|_| stopping())?;
    answer.await.map_err(|_| stopping())
}

/// Asks the running process.
pub async fn ask(method: Method, target: &str) -> Result<(StatusCode, Value), String> {
    let path = path();
    let stream = UnixStream::connect(&path)
        .await
        .map_err(|e| format!("cannot reach 3lisx at {path:?}: {e}"))?;
    talk(stream, method, target)
        .await
        .map_err(|e| format!("no answer from 3lisx: {e}"))
}

async fn talk(
    stream: UnixStream,
    method: Method,
    target: &str,
) -> Result<(StatusCode, Value), Box<dyn std::error::Error>> {
    let (mut sender, connection) =
        client::conn::http1::handshake::<_, Full<Bytes>>(TokioIo::new(stream)).await?;
    tokio::spawn(connection);
    let request = Request::builder()
        .method(method)
        .uri(target)
        .header("host", "3lisx")
        .body(Full::default())?;
    let response = sender.send_request(request).await?;
    let status = response.status();
    let body = response.into_body().collect().await?.to_bytes();
    Ok((status, serde_json::from_slice(&body)?))
}
