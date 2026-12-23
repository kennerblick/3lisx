//! Single sites, with the same names as in the configuration file.

use std::time::Duration;

use axum::{
    extract::{Path, State, rejection::PathRejection},
    http::{HeaderMap, StatusCode},
};
use elisx_config::Site;
use serde_json::json;

use super::{
    Active, Answer, App, Body, Comment, Options, change, json_answer,
    parts::{read, unknown},
    text,
};
use crate::{
    caller::Caller,
    edit::{find, put as put_part, remove},
    problem::Problem,
    tokens::Role,
};

/// For the next check of the same site by the same account. Each one asks the site itself.
const PAUSE: Duration = Duration::from_secs(30);

type Name = Result<Path<String>, PathRejection>;

pub async fn list(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let active = Active::load().await?;
    active.answer(&json!(active.config()?.sites))
}

pub async fn show(caller: Caller, name: Name) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let name = plain(name);
    let active = Active::load().await?;
    let config = active.config()?;
    let index = find::<Site>(&config, &name).ok_or_else(|| unknown::<Site>(&name))?;
    active.answer(&json!(config.sites[index]))
}

pub async fn put(
    State(app): State<App>,
    caller: Caller,
    name: Name,
    headers: HeaderMap,
    options: Options<Comment>,
    body: Body,
) -> Answer {
    caller.needs(Role::Administrator)?;
    let content = serde_json::from_str(&text(body)?)
        .map_err(|e| Problem::new(StatusCode::BAD_REQUEST, e.to_string()))?;
    let site: Site = read(content, &plain(name))?;
    let active = Active::load().await?;
    active.must_be_the_base(&headers)?;
    let text = put_part(&active.text, &site).map_err(failure)?;
    change(app, caller, &headers, options, text).await
}

pub async fn delete(
    State(app): State<App>,
    caller: Caller,
    name: Name,
    headers: HeaderMap,
    options: Options<Comment>,
) -> Answer {
    caller.needs(Role::Administrator)?;
    let name = plain(name);
    let active = Active::load().await?;
    active.must_be_the_base(&headers)?;
    let text = remove::<Site>(&active.text, &name).map_err(failure)?;
    let text = text.ok_or_else(|| unknown::<Site>(&name))?;
    change(app, caller, &headers, options, text).await
}

/// Looks for weaknesses of an active site. Asks for it by its name, see ADR-0024.
pub async fn scan(State(app): State<App>, caller: Caller, name: Name) -> Answer {
    caller.needs(Role::Operator)?;
    let name = plain(name);
    let config = Active::load().await?.config()?;
    let index = find::<Site>(&config, &name).ok_or_else(|| unknown::<Site>(&name))?;
    let only_one = app.scan.clone().try_lock_owned().map_err(|_| {
        let message = "another security check is running";
        Problem::too_many(message, Duration::from_secs(10))
    })?;
    let hosts = config.sites[index].hosts.join(" ");
    app.cooldowns
        .start(&caller, &format!("scan {hosts}"), PAUSE)?;
    // Goes on if the client leaves, so that it is in the audit log, and the next one waits.
    let checking = tokio::spawn(async move {
        let _only_one = only_one;
        let report = elisx_scan::check(&config, &config.sites[index]).await;
        let result = match &report {
            Ok(report) => format!("{} findings", report.findings.len()),
            Err(message) => message.clone(),
        };
        caller.record(report.is_ok(), &format!("{hosts}: {result}"));
        report
    });
    let report = checking.await.map_err(failure)?;
    Ok(json_answer(&json!(report.map_err(failure)?)))
}

/// A path that is not valid text is not the name of any site.
fn plain(name: Name) -> String {
    name.map(|Path(name)| name).unwrap_or_default()
}

fn failure(e: impl ToString) -> Problem {
    Problem::internal(e.to_string())
}
