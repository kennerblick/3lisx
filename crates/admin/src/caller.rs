use std::sync::Arc;

use axum::{
    extract::FromRequestParts,
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{AUTHORIZATION, COOKIE, HOST, ORIGIN},
        request::Parts,
    },
};
use elisx_proxy::event;

use crate::{
    api::App,
    database::Database,
    problem::Problem,
    tokens::{Account, Role},
};

/// Browsers only accept the prefix `__Host-` together with strict rules.
pub const COOKIE_NAME: &str = "__Host-3lisx";

/// Whoever sent a valid token or has a session, and what they want to do.
pub struct Caller {
    pub account: Account,
    /// The key of the session, `None` with a token.
    pub session: Option<String>,
    action: String,
    database: Arc<Database>,
}

impl Caller {
    pub fn new(account: Account, action: String, database: Arc<Database>) -> Self {
        Self {
            account,
            session: None,
            action,
            database,
        }
    }

    pub fn needs(&self, role: Role) -> Result<(), Problem> {
        if self.account.role >= role {
            return Ok(());
        }
        let message = format!("this needs the role {role}");
        self.record(false, &message);
        Err(Problem::new(StatusCode::FORBIDDEN, message))
    }

    /// Writes the action to the audit log, and to the log of the process in case the
    /// first one fails.
    pub fn record(&self, done: bool, detail: &str) {
        let (who, action) = (&self.account.name, &self.action);
        let kind = if done { "done" } else { "refused" };
        event(kind, format!("{who}: {action}: {detail}"));
        if let Err(message) = self.database.record(who, action, done, detail) {
            event("audit log not written", message);
        }
    }
}

impl FromRequestParts<App> for Caller {
    type Rejection = Problem;

    /// Requests without a valid token or session do not get into the audit log: otherwise
    /// anyone could fill the disk.
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Problem> {
        let headers = &parts.headers;
        let (found, session) = match headers.get(AUTHORIZATION) {
            Some(header) => {
                let token = bearer(header).unwrap_or_default();
                (app.database.find_token(token), None)
            }
            None => {
                let key = session_key(headers).unwrap_or_default();
                (app.database.find_session(key), Some(key.to_owned()))
            }
        };
        let account = found.map_err(Problem::internal)?.ok_or_else(|| {
            let message = "a valid token or session is missing";
            Problem::new(StatusCode::UNAUTHORIZED, message)
        })?;
        if session.is_some() && !matches!(parts.method, Method::GET | Method::HEAD) {
            must_be_same_origin(headers)?;
        }
        let action = format!("{} {}", parts.method, parts.uri.path());
        let action = action.chars().take(200).collect();
        Ok(Self {
            session,
            ..Self::new(account, action, app.database.clone())
        })
    }
}

/// Browsers add a cookie to requests from other websites as well. They name the website in
/// `Origin`, which its scripts cannot change.
pub fn must_be_same_origin(headers: &HeaderMap) -> Result<(), Problem> {
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok());
    let own = text(HOST).map(|host| format!("https://{host}"));
    if own.is_some() && text(ORIGIN) == own.as_deref() {
        return Ok(());
    }
    let message = "Origin does not name this server";
    Err(Problem::new(StatusCode::FORBIDDEN, message))
}

fn bearer(header: &HeaderValue) -> Option<&str> {
    let (scheme, token) = header.to_str().ok()?.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token)
}

fn session_key(headers: &HeaderMap) -> Option<&str> {
    let cookies = headers.get_all(COOKIE).iter();
    cookies
        .filter_map(|cookies| cookies.to_str().ok())
        .flat_map(|cookies| cookies.split(';'))
        .filter_map(|cookie| cookie.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE_NAME)
        .map(|(_, key)| key)
}
