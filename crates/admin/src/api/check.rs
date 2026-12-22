//! Looks at a configuration without activating it. Only administrators learn something about
//! the files that it names (ADR-0041).

use std::collections::BTreeMap;

use axum::{
    extract::State,
    http::{Request, StatusCode},
};
use elisx_config::{Certificate, Config, Problem as Finding, Severity, Site, Upstream};
use elisx_config::{lost_protection, parse};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::task::spawn_blocking;

use super::{
    Active, Answer, App, Body, json_answer,
    parts::{read, unknown},
    text,
};
use crate::{
    caller::Caller,
    core,
    edit::{Part, put, remove},
    problem::Problem,
    tokens::Role,
};

/// Each change reads the whole configuration again.
const MOST_CHANGES: usize = 100;
/// For everybody but administrators, because the work grows faster than the configuration.
const LARGEST_BODY: usize = 256 * 1024;
const LARGEST_SIZE: usize = 1000;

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

/// A configuration and what was found out about it.
struct Examined {
    active: Active,
    text: String,
    result: Value,
}

pub async fn check(State(app): State<App>, caller: Caller, body: Body) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let text = limited_text(&caller, body)?;
    let examined = examine(&app, &caller, move |_| Ok(text)).await?;
    Ok(json_answer(&examined.result))
}

/// Shows what the configuration would be.
pub async fn edit(State(app): State<App>, caller: Caller, body: Body) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let bad = |message: String| Problem::new(StatusCode::BAD_REQUEST, message);
    let edit: Edit =
        serde_json::from_str(&limited_text(&caller, body)?).map_err(|e| bad(e.to_string()))?;
    if edit.certificate.len() + edit.upstream.len() + edit.site.len() > MOST_CHANGES {
        return Err(bad(format!("more than {MOST_CHANGES} changes at once")));
    }
    let examined = examine(&app, &caller, move |active| edited(active, edit));
    let Examined {
        active,
        text,
        mut result,
    } = examined.await?;
    result["configuration"] = text.into();
    active.answer(&result)
}

fn limited_text(caller: &Caller, body: Body) -> Result<String, Problem> {
    let text = text(body)?;
    if text.len() > LARGEST_BODY && !is_administrator(caller) {
        let message = "only administrators can send more than 256 KiB";
        return Err(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, message));
    }
    Ok(text)
}

fn is_administrator(caller: &Caller) -> bool {
    caller.account.role >= Role::Administrator
}

/// Checks what `change` makes of the active configuration.
async fn examine(
    app: &App,
    caller: &Caller,
    change: impl FnOnce(&str) -> Result<String, Problem> + Send + 'static,
) -> Result<Examined, Problem> {
    let turn = app.checks.turn(&caller.account.name).await?;
    let caller = caller.clone();
    // Goes on if the client leaves, so that it is in the audit log, and the next check waits.
    let examining = tokio::spawn(async move {
        let _turn = turn;
        let examined = examine_now(&caller, change).await;
        if let Ok(examined) = &examined {
            let detail = match examined.result["valid"] == true {
                true => "valid",
                false => "has errors",
            };
            caller.record(true, detail);
        }
        examined
    });
    examining
        .await
        .map_err(|e| Problem::internal(e.to_string()))?
}

async fn examine_now(
    caller: &Caller,
    change: impl FnOnce(&str) -> Result<String, Problem> + Send + 'static,
) -> Result<Examined, Problem> {
    let active = Active::load().await?;
    let sees_files = is_administrator(caller);
    let old = active.text.clone();
    let work = spawn_blocking(move || {
        let text = change(&old)?;
        let new = parse(&text).ok();
        if !sees_files {
            must_be_small(new.as_ref())?;
        }
        let result = (!sees_files).then(|| check_text(&text));
        let old = parse(&old).map_err(Problem::internal)?;
        let warnings = new.map(|new| lost_protection(&old, &new));
        Ok::<_, Problem>((text, result, warnings.unwrap_or_default()))
    });
    let work = work.await.map_err(|e| Problem::internal(e.to_string()))?;
    let (text, result, warnings) = work?;
    let mut result = match result {
        Some(result) => result,
        None => check_with_files(text.clone()).await?,
    };
    if let Some(problems) = result["problems"].as_array_mut() {
        problems.extend(warnings.iter().map(|warning| json!(warning)));
    }
    result["files_checked"] = sees_files.into();
    Ok(Examined {
        active,
        text,
        result,
    })
}

fn must_be_small(config: Option<&Config>) -> Result<(), Problem> {
    if config.is_none_or(|config| config.size() <= LARGEST_SIZE) {
        return Ok(());
    }
    let message = "only administrators can check a configuration with so many entries";
    Err(Problem::new(StatusCode::PAYLOAD_TOO_LARGE, message))
}

/// Without asking the server, which could tell which files exist.
fn check_text(text: &str) -> Value {
    let (_, problems): (_, Vec<Finding>) = elisx_tls::examine(text, false);
    let valid = !problems.iter().any(|p| p.severity == Severity::Error);
    json!({ "valid": valid, "problems": problems })
}

async fn check_with_files(text: String) -> Result<Value, Problem> {
    let checked = core::send(Request::post("/check"), text).await?;
    serde_json::from_str(checked.body()).map_err(|e| Problem::internal(e.to_string()))
}

fn edited(active: &str, edit: Edit) -> Result<String, Problem> {
    let mut text = active.to_owned();
    apply::<Certificate>(&mut text, edit.certificate)?;
    apply::<Upstream>(&mut text, edit.upstream)?;
    apply::<Site>(&mut text, edit.site)?;
    Ok(text)
}

/// Applies changes in JSON that can contain anything. What comes out must still be TOML.
#[cfg(fuzzing)]
pub fn edit_fuzzed(active: &str, changes: &str) {
    let Ok(edit) = serde_json::from_str(changes) else {
        return;
    };
    if active.parse::<toml_edit::DocumentMut>().is_err() {
        return;
    }
    if let Ok(text) = edited(active, edit) {
        assert!(text.parse::<toml_edit::DocumentMut>().is_ok(), "{text}");
    }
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
