use std::sync::Arc;

use axum::{
    extract::FromRequestParts,
    http::{HeaderValue, StatusCode, header::AUTHORIZATION, request::Parts},
};
use elisx_proxy::event;

use crate::{
    api::App,
    database::Database,
    problem::Problem,
    tokens::{Role, Token},
};

/// Whoever sent a valid token, and what they want to do.
pub struct Caller {
    pub token: Token,
    action: String,
    database: Arc<Database>,
}

impl Caller {
    pub fn needs(&self, role: Role) -> Result<(), Problem> {
        if self.token.role >= role {
            return Ok(());
        }
        let message = format!("this needs the role {role}");
        self.record(false, &message);
        Err(Problem::new(StatusCode::FORBIDDEN, message))
    }

    /// Writes the action to the audit log, and to the log of the process in case the
    /// first one fails.
    pub fn record(&self, done: bool, detail: &str) {
        let (who, action) = (&self.token.name, &self.action);
        let kind = if done { "done" } else { "refused" };
        event(kind, format!("{who}: {action}: {detail}"));
        if let Err(message) = self.database.record(who, action, done, detail) {
            event("audit log not written", message);
        }
    }
}

impl FromRequestParts<App> for Caller {
    type Rejection = Problem;

    /// Requests without a valid token do not get into the audit log: otherwise anyone
    /// could fill the disk.
    async fn from_request_parts(parts: &mut Parts, app: &App) -> Result<Self, Problem> {
        let token = parts.headers.get(AUTHORIZATION).and_then(bearer);
        let found = match token {
            Some(token) => app.database.find_token(token).map_err(Problem::internal)?,
            None => None,
        };
        let token = found
            .ok_or_else(|| Problem::new(StatusCode::UNAUTHORIZED, "a valid token is missing"))?;
        let action = format!("{} {}", parts.method, parts.uri.path());
        Ok(Self {
            token,
            action: action.chars().take(200).collect(),
            database: app.database.clone(),
        })
    }
}

fn bearer(header: &HeaderValue) -> Option<&str> {
    let (scheme, token) = header.to_str().ok()?.split_once(' ')?;
    scheme.eq_ignore_ascii_case("bearer").then_some(token)
}
