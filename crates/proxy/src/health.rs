use std::{convert::Infallible, sync::Arc, time::Duration};

use http_body_util::Full;
use hyper::{
    Method, Request, Response, StatusCode, body::Bytes, server::conn::http1, service::service_fn,
};
use hyper_util::rt::TokioIo;
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};

use crate::endpoint::accept;

const PATH: &str = "/health";
const CONNECTIONS: usize = 16;
const PATIENCE: Duration = Duration::from_secs(5);

/// Answers health checks. Independent of the limits for
/// clients, so that a busy server still counts as healthy.
pub async fn serve(socket: Arc<TcpListener>) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = connections.join_next(), if !connections.is_empty() => {}
            (stream, _) = accept(&socket), if connections.len() < CONNECTIONS => {
                connections.spawn(timeout(PATIENCE, answer_one(stream)));
            }
        }
    }
}

async fn answer_one(stream: TcpStream) {
    let service = service_fn(async |request| Ok::<_, Infallible>(answer(&request)));
    let _ = http1::Builder::new()
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), service)
        .await;
}

fn answer<B>(request: &Request<B>) -> Response<Full<Bytes>> {
    let is_check = matches!(*request.method(), Method::GET | Method::HEAD);
    let (status, text) = if is_check && request.uri().path() == PATH {
        (StatusCode::OK, "ok\n")
    } else {
        (StatusCode::NOT_FOUND, "not found\n")
    };
    let mut response = Response::new(Full::from(text));
    *response.status_mut() = status;
    response
}
