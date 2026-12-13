//! Requests to the server over its control socket. Everything but success becomes a
//! [`Problem`].

use axum::http::{Request, Response, StatusCode, request::Builder};
use elisx_control::ask;

use crate::problem::Problem;

pub async fn get(path: &str) -> Result<Response<String>, Problem> {
    send(Request::get(path), String::new()).await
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
