//! The parts of a configuration that sites refer to, and changes of several parts at once.

use std::collections::BTreeMap;

use axum::http::{Request, StatusCode};
use elisx_config::{Certificate, Site, Upstream, lost_protection, parse};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Active, Answer, Body, text};
use crate::{
    caller::Caller,
    core,
    edit::{Part, put, remove},
    problem::Problem,
    tokens::Role,
};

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

/// New contents by name, `null` removes.
type Changes = BTreeMap<String, Option<Value>>;

/// Named as in the configuration file.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
struct Edit {
    certificate: Changes,
    upstream: Changes,
    site: Changes,
}

/// Shows what the configuration would be, without activating it.
pub async fn edit(caller: Caller, body: Body) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let edit: Edit = serde_json::from_str(&text(body)?)
        .map_err(|e| Problem::new(StatusCode::BAD_REQUEST, e.to_string()))?;
    let active = Active::load().await?;
    let mut text = active.text.clone();
    apply::<Certificate>(&mut text, edit.certificate)?;
    apply::<Upstream>(&mut text, edit.upstream)?;
    apply::<Site>(&mut text, edit.site)?;

    let mut content = examine(&active, text.clone()).await?;
    content["configuration"] = text.into();
    active.answer(&content)
}

/// Checks the text and compares it with the active configuration to find routes that lose
/// their login.
pub async fn examine(active: &Active, text: String) -> Result<Value, Problem> {
    let new = parse(&text);
    let checked = core::send(Request::post("/check"), text).await?;
    let mut content: Value =
        serde_json::from_str(checked.body()).map_err(|e| Problem::internal(e.to_string()))?;
    if let (Ok(old), Ok(new)) = (active.config(), new)
        && let Some(problems) = content["problems"].as_array_mut()
    {
        let warnings = lost_protection(&old, &new);
        problems.extend(warnings.iter().map(|warning| json!(warning)));
    }
    Ok(content)
}

fn apply<T: Part>(text: &mut String, changes: Changes) -> Result<(), Problem> {
    for (name, content) in changes {
        let changed = match content {
            Some(content) => put(text, &read::<T>(content, &name)?).map(Some),
            None => remove::<T>(text, &name),
        };
        let changed = changed.map_err(|e| Problem::internal(e.to_string()))?;
        *text = changed.ok_or_else(|| unknown::<T>(&name))?;
    }
    Ok(())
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
