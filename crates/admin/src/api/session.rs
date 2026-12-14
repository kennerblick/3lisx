//! Log in, log out, change the own password. Everything else works with a session as it
//! does with a token.

use std::net::IpAddr;

use axum::{
    Extension,
    extract::State,
    http::{HeaderMap, HeaderValue, StatusCode, header::SET_COOKIE},
    response::{IntoResponse, Response},
};
use elisx_proxy::event;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;

use super::{Answer, App, Body, json_answer, text};
use crate::{
    caller::{COOKIE_NAME, Caller, must_be_same_origin},
    login::Proof,
    problem::Problem,
    tokens::Role,
    users::{LONGEST_PASSWORD, SHORTEST_PASSWORD},
};

/// The address that a connection comes from.
#[derive(Clone, Copy)]
pub struct Client(pub IpAddr);

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    name: String,
    password: String,
    /// Of the second factor.
    #[serde(default)]
    code: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct NewPassword {
    current: String,
    new: String,
}

pub async fn log_in(
    State(app): State<App>,
    Extension(Client(client)): Extension<Client>,
    headers: HeaderMap,
    body: Body,
) -> Answer {
    // Otherwise another website could log somebody in with a foreign account.
    must_be_same_origin(&headers)?;
    let Credentials {
        name,
        password,
        code,
    } = read(body)?;
    let proof = app.login.check_both(client, &name, &password, &code);
    let proof = proof.await?;
    if proof != Proof::Complete {
        // Not in the audit log: otherwise anyone could fill the disk.
        let problem = proof.problem(StatusCode::UNAUTHORIZED, "name or password is wrong");
        event("login refused", format!("{client}: {}", problem.detail));
        return Err(problem);
    }
    let key = app.database.create_session(&name);
    let key = key.map_err(Problem::internal)?;
    let found = app.database.find_session(&key).map_err(Problem::internal)?;
    let account = found.ok_or_else(|| Problem::internal("the user was deleted"))?;
    let caller = Caller::new(account, "POST /session".into(), app.database.clone());
    caller.record(true, &format!("logged in from {client}"));
    let mut response = describe(&caller);
    let cookie = cookie(&key, "")?;
    response.headers_mut().insert(SET_COOKIE, cookie);
    Ok(response)
}

pub async fn show(caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    Ok(describe(&caller))
}

pub async fn log_out(State(app): State<App>, caller: Caller) -> Answer {
    caller.needs(Role::ReadOnly)?;
    let key = session_of(&caller)?;
    app.database.end_session(key).map_err(Problem::internal)?;
    let cookie = cookie("", "; Max-Age=0")?;
    Ok((StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response())
}

/// Ends all sessions of the user, also this one.
pub async fn change_password(
    State(app): State<App>,
    Extension(Client(client)): Extension<Client>,
    caller: Caller,
    body: Body,
) -> Answer {
    caller.needs(Role::ReadOnly)?;
    session_of(&caller)?;
    let NewPassword { current, new } = read(body)?;
    if new.chars().count() < SHORTEST_PASSWORD || new.len() > LONGEST_PASSWORD {
        let message = "a password has at least 12 characters and at most 1000 bytes";
        return Err(Problem::new(StatusCode::BAD_REQUEST, message));
    }
    let name = &caller.account.name;
    if !app.login.check(client, name, &current).await? {
        let message = "the current password is wrong";
        caller.record(false, message);
        return Err(Problem::new(StatusCode::FORBIDDEN, message));
    }
    app.login.set_password(name, &new).await?;
    caller.record(true, "");
    Ok(StatusCode::NO_CONTENT.into_response())
}

fn describe(caller: &Caller) -> Response {
    let account = &caller.account;
    json_answer(&json!({ "name": account.name, "role": account.role.name() }))
}

pub fn session_of(caller: &Caller) -> Result<&str, Problem> {
    let message = "this needs a session, not a token";
    let key = caller.session.as_deref();
    key.ok_or_else(|| Problem::new(StatusCode::BAD_REQUEST, message))
}

/// Scripts cannot read the cookie, and browsers only send it over HTTPS to this host and
/// for requests that come from its own pages.
fn cookie(key: &str, end: &str) -> Result<HeaderValue, Problem> {
    let cookie = format!("{COOKIE_NAME}={key}; Path=/; Secure; HttpOnly; SameSite=Strict{end}");
    HeaderValue::from_str(&cookie).map_err(|e| Problem::internal(e.to_string()))
}

/// The message does not repeat what was sent, because it may contain a password.
pub fn read<T: DeserializeOwned>(body: Body) -> Result<T, Problem> {
    let text = text(body)?;
    serde_json::from_str(&text)
        .map_err(|_| Problem::new(StatusCode::BAD_REQUEST, "unexpected content"))
}
