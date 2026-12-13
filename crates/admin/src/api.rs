use std::sync::Arc;

use axum::{
    Router,
    extract::{DefaultBodyLimit, FromRequestParts, State, rejection::StringRejection},
    http::{
        HeaderMap, HeaderValue, StatusCode,
        header::{AUTHORIZATION, CACHE_CONTROL, CONTENT_TYPE, ETAG, IF_MATCH},
        request::Parts,
    },
    middleware::map_response,
    response::{IntoResponse, Response},
    routing::{get, post},
};
use elisx_proxy::event;

use crate::{
    config_file::{ConfigFile, ask_core},
    problem::Problem,
    tokens::{Role, Token, Tokens},
};

const LARGEST_BODY: usize = 1024 * 1024;
const JSON: &str = "application/json";
const TOML: &str = "application/toml";

type Answer = Result<Response, Problem>;
type Body = Result<String, StringRejection>;

#[derive(Clone)]
pub struct App {
    pub tokens: Arc<Tokens>,
    pub file: Arc<ConfigFile>,
}

/// Each handler names the role it needs.
pub fn routes(app: App) -> Router {
    let api = Router::new()
        .route("/status", get(status))
        .route("/config", get(config).put(activate))
        .route("/config/check", post(check));
    Router::new()
        .nest("/api/v1", api)
        .fallback(async || Problem::new(StatusCode::NOT_FOUND, "unknown path"))
        .method_not_allowed_fallback(async || {
            Problem::new(StatusCode::METHOD_NOT_ALLOWED, "unknown method")
        })
        .layer(DefaultBodyLimit::max(LARGEST_BODY))
        .layer(map_response(forbid_storing))
        .with_state(app)
}

async fn status(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let status = ask_core("GET", "/status", String::new(), None).await?;
    Ok(answer(JSON, status))
}

async fn config(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let config = ask_core("GET", "/config", String::new(), None).await?;
    Ok(answer(TOML, config))
}

async fn check(caller: Caller, body: Body) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let result = ask_core("POST", "/check", text(body)?, None).await?;
    Ok(answer(JSON, result))
}

async fn activate(
    State(app): State<App>,
    caller: Caller,
    headers: HeaderMap,
    body: Body,
) -> Answer {
    caller.needs(Role::Operator)?;
    let (text, base) = (text(body)?, headers.get(IF_MATCH).cloned());
    // Goes on if the client leaves, otherwise file and server could differ.
    let change = tokio::spawn(async move { app.file.activate(text, base).await });
    let result = change.await.map_err(|e| Problem::internal(e.to_string()))?;
    let outcome = match result {
        Ok(_) => "configuration activated",
        Err(_) => "configuration refused",
    };
    event(outcome, format!("token {:?}", caller.0.name));
    Ok(answer(JSON, result?))
}

fn text(body: Body) -> Result<String, Problem> {
    body.map_err(|e| Problem::new(e.status(), e.body_text()))
}

fn answer(kind: &'static str, from_core: axum::http::Response<String>) -> Response {
    let (mut head, body) = from_core.into_parts();
    let mut response = ([(CONTENT_TYPE, kind)], body).into_response();
    if let Some(tag) = head.headers.remove(ETAG) {
        response.headers_mut().insert(ETAG, tag);
    }
    response
}

async fn forbid_storing(mut response: Response) -> Response {
    let never = HeaderValue::from_static("no-store");
    response.headers_mut().insert(CACHE_CONTROL, never);
    response
}

/// Whoever sent a valid token.
struct Caller(Token);

impl Caller {
    fn needs(&self, role: Role) -> Result<(), Problem> {
        if self.0.role >= role {
            return Ok(());
        }
        let message = format!("this needs the role {role}");
        Err(Problem::new(StatusCode::FORBIDDEN, message))
    }
}

impl FromRequestParts<App> for Caller {
    type Rejection = Problem;

    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Problem> {
        let token = parts.headers.get(AUTHORIZATION).and_then(bearer);
        let found = match token {
            Some(token) => app.tokens.find(token).map_err(Problem::internal)?,
            None => None,
        };
        let missing = || Problem::new(StatusCode::UNAUTHORIZED, "a valid token is missing");
        found.map(Self).ok_or_else(missing)
    }
}

fn bearer(header: &HeaderValue) -> Option<&str> {
    let (scheme, token) = header.to_str().ok()?.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token)
}
