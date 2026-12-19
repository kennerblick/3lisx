use std::{
    convert::Infallible,
    fs,
    io::{self, ErrorKind},
    os::unix::{
        fs::{MetadataExt, PermissionsExt},
        net,
    },
    path::Path,
    time::Duration,
};

use elisx_config::check_directory;
use elisx_control::{COMMAND_LINE, USER, socket_path};
use elisx_proxy::event;
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::{
    Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::HeaderValue,
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use rustix::{fs::Mode, process::umask};
use tokio::{
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
    task::JoinSet,
    time::{sleep, timeout},
};

use super::{Question, error, peers::Peers};

const CONNECTIONS: usize = 16;
const PATIENCE: Duration = Duration::from_secs(30);
const LARGEST_CONFIGURATION: usize = 1024 * 1024;

pub fn listen() -> io::Result<UnixListener> {
    let path = socket_path();
    let describe = |e: io::Error| io::Error::other(format!("{path:?}: {e}"));
    let directory = path.parent().unwrap_or(Path::new("/"));
    check_directory(directory, 0o022).map_err(io::Error::other)?;
    match net::UnixStream::connect(&path) {
        Ok(_) => return Err(describe(io::Error::other("used by another process"))),
        // Left over from a process that ended.
        Err(e) if e.kind() == ErrorKind::ConnectionRefused => {
            fs::remove_file(&path).map_err(describe)?;
        }
        Err(_) => {}
    }
    let listener = bind_privately(&path).map_err(describe)?;
    let mode = fs::Permissions::from_mode(mode_for(&path));
    fs::set_permissions(&path, mode).map_err(describe)?;
    Ok(listener)
}

/// Nobody else can connect before the rights are set.
fn bind_privately(path: &Path) -> io::Result<UnixListener> {
    let usual = umask(Mode::from_raw_mode(0o077));
    let listener = UnixListener::bind(path);
    umask(usual);
    listener
}

/// A group may only connect if the directory hands down its own group (setgid).
fn mode_for(path: &Path) -> u32 {
    let directory = path.parent().and_then(|parent| fs::metadata(parent).ok());
    match directory {
        Some(directory) if directory.mode() & 0o2000 != 0 => 0o660,
        _ => 0o600,
    }
}

pub async fn serve(listener: UnixListener, questions: mpsc::Sender<Question>) {
    serve_peers(listener, questions, Peers::known()).await;
}

async fn serve_peers(listener: UnixListener, questions: mpsc::Sender<Question>, peers: Peers) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = connections.join_next(), if !connections.is_empty() => {}
            accepted = listener.accept(), if connections.len() < CONNECTIONS => match accepted {
                Ok((stream, _)) => {
                    if let Some(user) = admitted(&stream, peers) {
                        let names_users = peers.may_name_users(user);
                        let serve = serve_one(stream, questions.clone(), names_users);
                        connections.spawn(timeout(PATIENCE, serve));
                    }
                }
                // Most likely too many open files.
                Err(_) => sleep(Duration::from_millis(100)).await,
            }
        }
    }
}

/// The user at the other end. Others are sent away at once, so that they occupy nothing.
fn admitted(stream: &UnixStream, peers: Peers) -> Option<u32> {
    let user = stream.peer_cred().ok()?.uid();
    if !peers.admit(user) {
        event("control socket refused", format!("user {user}"));
        return None;
    }
    Some(user)
}

async fn serve_one(stream: UnixStream, questions: mpsc::Sender<Question>, names_users: bool) {
    let service = service_fn(async |mut request: Request<Incoming>| {
        if !names_users {
            let user = HeaderValue::from_static(COMMAND_LINE);
            request.headers_mut().insert(USER, user);
        }
        let response = forward(request, &questions).await.unwrap_or_else(|e| e);
        Ok::<_, Infallible>(response.map(|text| Full::new(Bytes::from(text))))
    });
    let _ = http1::Builder::new()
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

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    use super::*;

    const ACTIVATION: &str = "PUT /config HTTP/1.1\r\nhost: 3lisx\r\n3lisx-user: kim\r\n\r\n";

    /// Who wants a change according to the question that arrives, `None` if none does.
    async fn attribution(name: &str, peers: Peers) -> Option<String> {
        let file = format!("elisx-peers-{name}-{}", std::process::id());
        let path = std::env::temp_dir().join(file);
        let listener = UnixListener::bind(&path).unwrap();
        let (sender, mut questions) = mpsc::channel(1);
        let mut task = JoinSet::new();
        task.spawn(serve_peers(listener, sender, peers));
        let mut stream = UnixStream::connect(&path).await.unwrap();
        fs::remove_file(&path).unwrap();
        // May fail, because strangers are sent away at once.
        let _ = stream.write_all(ACTIVATION.as_bytes()).await;
        tokio::select! {
            question = questions.recv() => {
                let user = question?.request.headers()[USER].to_str().unwrap().to_owned();
                Some(user)
            }
            _ = stream.read_u8() => None,
        }
    }

    #[tokio::test]
    async fn strangers_are_sent_away_and_only_the_management_names_users() {
        let me = rustix::process::geteuid().as_raw();
        let management = Peers {
            own: me + 1,
            management: Some(me),
        };
        assert_eq!(
            attribution("management", management).await.as_deref(),
            Some("kim")
        );
        let strangers = Peers {
            own: me + 1,
            management: None,
        };
        // Root may do everything, but appears as root.
        let expected = (me == 0).then_some(COMMAND_LINE);
        assert_eq!(
            attribution("stranger", strangers).await.as_deref(),
            expected
        );
    }

    #[tokio::test]
    async fn root_cannot_name_somebody_else() {
        let (mut client, server) = UnixStream::pair().unwrap();
        client.write_all(ACTIVATION.as_bytes()).await.unwrap();
        let (sender, mut questions) = mpsc::channel(1);
        let mut task = JoinSet::new();
        task.spawn(serve_one(server, sender, false));
        let question = questions.recv().await.unwrap();
        assert_eq!(question.request.headers()[USER], COMMAND_LINE);
    }
}
