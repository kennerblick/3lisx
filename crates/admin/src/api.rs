mod active;
mod parts;
mod second_factor;
mod session;
mod sites;

use active::Active;
pub use session::Client;

use std::sync::Arc;

use axum::{
    Router,
    extract::{
        DefaultBodyLimit, Path, Query, State,
        rejection::{PathRejection, QueryRejection, StringRejection},
    },
    http::{
        HeaderMap, Request, StatusCode,
        header::{CONTENT_TYPE, ETAG, IF_MATCH},
    },
    middleware::map_response,
    response::{IntoResponse, Response},
    routing::{MethodRouter, get, post, put},
};
use serde::Deserialize;
use serde_json::{Value, json};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::sync::Mutex;

use crate::{
    audit::Entry,
    caller::Caller,
    config_file::{Change, ConfigFile},
    core,
    database::Database,
    gui,
    login::Login,
    openapi,
    problem::Problem,
    tokens::Role,
};

const LARGEST_BODY: usize = 1024 * 1024;
const JSON: &str = "application/json";
const TOML: &str = "application/toml";

type Answer = Result<Response, Problem>;
type Body = Result<String, StringRejection>;
type Version = Result<Path<String>, PathRejection>;
type Options<T> = Result<Query<T>, QueryRejection>;

#[derive(Clone)]
pub struct App {
    pub database: Arc<Database>,
    pub file: Arc<ConfigFile>,
    pub login: Arc<Login>,
    /// Held during a security check, so that there is only one at a time.
    pub scan: Arc<Mutex<()>>,
}

/// Each handler names the role it needs. Described in `openapi.json`.
pub fn endpoints() -> [(&'static str, MethodRouter<App>); 21] {
    [
        ("/openapi.json", get(description)),
        (
            "/session",
            get(session::show)
                .post(session::log_in)
                .delete(session::log_out),
        ),
        ("/session/password", put(session::change_password)),
        (
            "/session/second-factor",
            get(second_factor::show)
                .post(second_factor::propose)
                .put(second_factor::add),
        ),
        ("/session/second-factor/remove", post(second_factor::remove)),
        ("/status", get(status)),
        ("/config", get(config).put(activate)),
        ("/config/check", post(check)),
        ("/config/edit", post(parts::edit)),
        ("/config/versions", get(versions)),
        ("/config/versions/{id}", get(version)),
        ("/config/versions/{id}/activate", post(activate_version)),
        ("/listeners", get(parts::listeners)),
        ("/certificates", get(parts::certificates)),
        ("/upstreams", get(parts::upstreams)),
        ("/logins", get(parts::logins)),
        ("/sites", get(sites::list)),
        (
            "/sites/{name}",
            get(sites::show).put(sites::put).delete(sites::delete),
        ),
        ("/sites/{name}/scan", post(sites::scan)),
        ("/cache/clear", post(clear_cache)),
        ("/audit", get(audit)),
    ]
}

pub fn routes(app: App) -> Router {
    let api = endpoints()
        .into_iter()
        .fold(Router::new(), |api, (path, handlers)| {
            api.route(path, handlers)
        });
    Router::new()
        .nest("/api/v1", api)
        .merge(gui::routes())
        .fallback(async || Problem::new(StatusCode::NOT_FOUND, "unknown path"))
        .method_not_allowed_fallback(async || {
            Problem::new(StatusCode::METHOD_NOT_ALLOWED, "unknown method")
        })
        .layer(DefaultBodyLimit::max(LARGEST_BODY))
        .layer(map_response(gui::protect))
        .with_state(app)
}

async fn description(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    Ok(([(CONTENT_TYPE, JSON)], openapi::DOCUMENT).into_response())
}

async fn status(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    Ok(answer(JSON, core::get("/status").await?))
}

async fn config(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    Ok(answer(TOML, core::get("/config").await?))
}

async fn check(caller: Caller, body: Body) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let active = Active::load().await?;
    let result = parts::examine(&active, text(body)?).await?;
    Ok(([(CONTENT_TYPE, JSON)], result.to_string()).into_response())
}

async fn versions(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    Ok(answer(JSON, core::get("/versions").await?))
}

async fn version(caller: Caller, id: Version) -> Answer {
    caller.needs(Role::ReadOnly)?;
    Ok(answer(TOML, kept(id).await?))
}

async fn activate(
    State(app): State<App>,
    caller: Caller,
    headers: HeaderMap,
    options: Options<Comment>,
    body: Body,
) -> Answer {
    caller.needs(Role::Operator)?;
    let text = text(body)?;
    change(app, caller, &headers, options, text).await
}

async fn activate_version(
    State(app): State<App>,
    caller: Caller,
    id: Version,
    headers: HeaderMap,
    options: Options<Comment>,
) -> Answer {
    caller.needs(Role::Operator)?;
    let text = kept(id).await?.into_body();
    change(app, caller, &headers, options, text).await
}

#[derive(Deserialize)]
struct Comment {
    #[serde(default)]
    comment: String,
}

async fn change(
    app: App,
    caller: Caller,
    headers: &HeaderMap,
    options: Options<Comment>,
    text: String,
) -> Answer {
    let comment = query(options)?.comment;
    let base = headers.get(IF_MATCH).cloned();
    let change = Change::new(text, base, &caller.account.name, &comment)?;
    // Goes on if the client leaves, otherwise file and server could differ.
    let change = tokio::spawn(async move {
        let result = app.file.activate(change).await;
        match &result {
            Ok(response) => {
                let active: Value = serde_json::from_str(response.body()).unwrap_or_default();
                let version = active["configuration"].as_str().unwrap_or_default();
                caller.record(true, &format!("{version} {comment}"));
            }
            Err(problem) => caller.record(false, &problem.detail),
        }
        result
    });
    let result = change.await.map_err(|e| Problem::internal(e.to_string()))?;
    Ok(answer(JSON, result?))
}

async fn clear_cache(caller: Caller) -> Answer {
    caller.needs(Role::Operator)?;
    let result = core::send(Request::post("/cache/clear"), String::new()).await;
    caller.record(result.is_ok(), "");
    Ok(answer(JSON, result?))
}

#[derive(Deserialize)]
struct Page {
    before: Option<i64>,
}

async fn audit(State(app): State<App>, caller: Caller, options: Options<Page>) -> Answer {
    caller.needs(Role::Administrator)?;
    let before = query(options)?.before;
    let entries = app.database.entries(before).map_err(Problem::internal)?;
    let entries: Vec<Value> = entries.iter().map(describe).collect();
    Ok(json_answer(&json!(entries)))
}

fn describe(entry: &Entry) -> Value {
    let time = OffsetDateTime::from_unix_timestamp(entry.time).ok();
    json!({
        "id": entry.id,
        "time": time.and_then(|time| time.format(&Rfc3339).ok()),
        "who": entry.who,
        "action": entry.action,
        "done": entry.done,
        "detail": entry.detail,
    })
}

/// A path that is not valid text is not the name of any version.
async fn kept(id: Version) -> Result<axum::http::Response<String>, Problem> {
    core::version(&id.map(|Path(id)| id).unwrap_or_default()).await
}

fn text(body: Body) -> Result<String, Problem> {
    body.map_err(|e| Problem::new(e.status(), e.body_text()))
}

fn query<T>(options: Options<T>) -> Result<T, Problem> {
    match options {
        Ok(Query(options)) => Ok(options),
        Err(e) => Err(Problem::new(e.status(), e.body_text())),
    }
}

fn json_answer(content: &Value) -> Response {
    ([(CONTENT_TYPE, JSON)], format!("{content}\n")).into_response()
}

fn answer(kind: &'static str, from_core: axum::http::Response<String>) -> Response {
    let (mut head, body) = from_core.into_parts();
    let mut response = ([(CONTENT_TYPE, kind)], body).into_response();
    if let Some(tag) = head.headers.remove(ETAG) {
        response.headers_mut().insert(ETAG, tag);
    }
    response
}
