//! Requests to the server over its control socket. Everything but success becomes a
//! [`Problem`].

use axum::http::{Request, Response, StatusCode, request::Builder};
use elisx_control::ask;

use crate::problem::Problem;

pub async fn get(path: &str) -> Result<Response<String>, Problem> {
    send(Request::get(path), String::new()).await
}

/// A version from the history. The beginning of its hash is enough.
pub async fn version(id: &str) -> Result<Response<String>, Problem> {
    if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Problem::new(StatusCode::NOT_FOUND, "no such version"));
    }
    get(&format!("/versions/{id}")).await
}

pub async fn send(request: Builder, text: String) -> Result<Response<String>, Problem> {
    let request = request.body(text);
    let request = request.map_err(|e| Problem::internal(e.to_string()))?;
    let response = ask(request)
        .await
        .map_err(|message| Problem::new(StatusCode::SERVICE_UNAVAILABLE, message))?;
    match response.status() {
        StatusCode::OK => Ok(response),
        _ => Err(Problem::from_core(&response)),
    }
}
