//! Lets other programs on this machine ask the running process. They speak HTTP
//! over a Unix socket that only the owner can open.

use elisx_config::{Problem, Severity};
use elisx_proxy::event;
use hyper::{
    Method, Request, Response, StatusCode,
    header::{ETAG, HeaderValue, IF_MATCH},
};
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinSet,
};

use crate::{
    check::examine,
    service::{Failure, Service},
};

#[cfg(unix)]
mod socket;

/// Only for development: other systems have no control socket.
#[cfg(not(unix))]
mod socket {
    pub fn listen() -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    pub async fn serve((): (), _questions: super::mpsc::Sender<super::Question>) {}
}

/// The open socket. Dropping it closes all its connections.
pub struct Control {
    questions: mpsc::Receiver<Question>,
    _task: JoinSet<()>,
}

/// A request that waits for its answer.
pub struct Question {
    request: Request<String>,
    reply: oneshot::Sender<Response<String>>,
}

impl Control {
    /// Without the socket, the server still does its work.
    pub fn open() -> Self {
        let (sender, questions) = mpsc::channel(1);
        let mut task = JoinSet::new();
        match socket::listen() {
            Ok(listener) => drop(task.spawn(socket::serve(listener, sender))),
            Err(e) => event("control socket not available", e),
        }
        Self {
            questions,
            _task: task,
        }
    }

    pub async fn next(&mut self) -> Question {
        match self.questions.recv().await {
            Some(question) => question,
            None => std::future::pending().await,
        }
    }
}

impl Question {
    pub fn answer(self, service: &mut Service) {
        let response = respond(service, &self.request);
        // Whoever asked may have left.
        let _ = self.reply.send(response);
    }
}

fn respond(service: &mut Service, request: &Request<String>) -> Response<String> {
    let text = request.body();
    match (request.method(), request.uri().path()) {
        (&Method::GET, "/status") => reply(
            StatusCode::OK,
            &json!({
                "version": env!("CARGO_PKG_VERSION"),
                "started": service.started,
                "configuration": service.version,
            }),
        ),
        (&Method::GET, "/config") => {
            let mut response = Response::new(service.text.clone());
            if let Ok(tag) = HeaderValue::from_str(&tag(service)) {
                response.headers_mut().insert(ETAG, tag);
            }
            response
        }
        (&Method::POST, "/check") => {
            let problems = examine(text, true).1;
            let valid = !problems.iter().any(|p| p.severity == Severity::Error);
            reply(
                StatusCode::OK,
                &json!({ "valid": valid, "problems": problems }),
            )
        }
        (&Method::POST, "/reload") => {
            let result = service.reload();
            activation(service, result)
        }
        (&Method::PUT, "/config") => {
            let Some(base) = request.headers().get(IF_MATCH) else {
                return error(
                    StatusCode::PRECONDITION_REQUIRED,
                    "If-Match with the configuration this one is based on is missing",
                );
            };
            if base.as_bytes() != tag(service).as_bytes() {
                return error(
                    StatusCode::PRECONDITION_FAILED,
                    "another configuration has become active",
                );
            }
            let result = service.activate(text);
            activation(service, result)
        }
        _ => error(StatusCode::NOT_FOUND, "unknown method or path"),
    }
}

fn activation(service: &Service, result: Result<Vec<Problem>, Failure>) -> Response<String> {
    match result {
        Ok(problems) => reply(
            StatusCode::OK,
            &json!({ "configuration": service.version, "problems": problems }),
        ),
        Err(Failure { message, problems }) => reply(
            StatusCode::UNPROCESSABLE_ENTITY,
            &json!({ "error": message, "problems": problems }),
        ),
    }
}

fn tag(service: &Service) -> String {
    format!("\"{}\"", service.version)
}

fn error(status: StatusCode, message: &str) -> Response<String> {
    reply(status, &json!({ "error": message }))
}

fn reply(status: StatusCode, content: &Value) -> Response<String> {
    let mut response = Response::new(format!("{content}\n"));
    *response.status_mut() = status;
    response
}
