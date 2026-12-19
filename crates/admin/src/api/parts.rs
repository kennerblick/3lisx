//! The parts of a configuration that sites refer to.

use axum::http::StatusCode;
use serde_json::{Value, json};

use super::{Active, Answer};
use crate::{caller::Caller, core, edit::Part, problem::Problem, tokens::Role};

pub async fn listeners(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let active = Active::load().await?;
    active.answer(&json!(active.config()?.listeners))
}

/// Adds the validity of those in use. One that is not obtained yet has none.
pub async fn certificates(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let active = Active::load().await?;
    let mut certificates = json!(active.config()?.certificates);
    let in_use: Vec<Value> = serde_json::from_str(core::get("/certificates").await?.body())
        .map_err(|e| Problem::internal(e.to_string()))?;
    for certificate in certificates.as_array_mut().into_iter().flatten() {
        let state = in_use.iter().find(|one| one["name"] == certificate["name"]);
        for (key, value) in state.and_then(Value::as_object).into_iter().flatten() {
            certificate[key] = value.clone();
        }
    }
    active.answer(&certificates)
}

pub async fn upstreams(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let active = Active::load().await?;
    active.answer(&json!(active.config()?.upstreams))
}

pub async fn logins(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let active = Active::load().await?;
    active.answer(&json!(active.config()?.logins))
}

/// The name in the content may be missing, but a different one is a mistake.
pub fn read<T: Part>(mut content: Value, name: &str) -> Result<T, Problem> {
    let bad = |message: String| Problem::new(StatusCode::BAD_REQUEST, message);
    if let Some(content) = content.as_object_mut() {
        content.entry("name").or_insert_with(|| name.into());
    }
    let part: T = serde_json::from_value(content).map_err(|e| bad(e.to_string()))?;
    if part.name() != Some(name) {
        return Err(bad(format!("{name:?} has another name in its content")));
    }
    Ok(part)
}

pub fn unknown<T: Part>(name: &str) -> Problem {
    let message = format!("no {} with the name {name:?}", T::KEY);
    Problem::new(StatusCode::NOT_FOUND, message)
}
