use std::{convert::Infallible, sync::Arc, time::Duration};

use http_body_util::Full;
use hyper::{
    Method, Request, Response, StatusCode,
    body::Bytes,
    header::{CONTENT_TYPE, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::TokioIo;
use tokio::{
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::timeout,
};

use crate::{endpoint::accept, metrics::Metrics};

const HEALTH: &str = "/health";
const METRICS: &str = "/metrics";
const METRICS_TYPE: &str = "application/openmetrics-text; version=1.0.0; charset=utf-8";
const CONNECTIONS: usize = 16;
const PATIENCE: Duration = Duration::from_secs(5);

/// Answers health checks and monitoring. Independent of the limits for clients, so
/// that a busy server still counts as healthy.
pub async fn serve(socket: Arc<TcpListener>, metrics: Metrics) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            _ = connections.join_next(), if !connections.is_empty() => {}
            (stream, _) = accept(&socket), if connections.len() < CONNECTIONS => {
                connections.spawn(timeout(PATIENCE, answer_one(stream, metrics.clone())));
            }
        }
    }
}

async fn answer_one(stream: TcpStream, metrics: Metrics) {
    let service = service_fn(async |request| Ok::<_, Infallible>(answer(&request, &metrics)));
    let _ = http1::Builder::new()
        .keep_alive(false)
        .serve_connection(TokioIo::new(stream), service)
        .await;
}

fn answer<B>(request: &Request<B>, metrics: &Metrics) -> Response<Full<Bytes>> {
    let may_ask = matches!(*request.method(), Method::GET | Method::HEAD);
    match request.uri().path() {
        HEALTH if may_ask => text(StatusCode::OK, "ok\n"),
        METRICS if may_ask => match metrics.text() {
            Some(Ok(figures)) => {
                let mut response = text(StatusCode::OK, figures);
                let kind = HeaderValue::from_static(METRICS_TYPE);
                response.headers_mut().insert(CONTENT_TYPE, kind);
                response
            }
            Some(Err(_)) => text(StatusCode::INTERNAL_SERVER_ERROR, "failed\n"),
            None => text(StatusCode::NOT_FOUND, "not found\n"),
        },
        _ => text(StatusCode::NOT_FOUND, "not found\n"),
    }
}

fn text(status: StatusCode, text: impl Into<Bytes>) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(text.into()));
    *response.status_mut() = status;
    response
}
