use std::time::Duration;

use axum::{
    http::{Response, StatusCode, header},
    response::IntoResponse,
};
use elisx_proxy::event;
use serde_json::{Value, json};

/// An error as described in RFC 9457.
pub struct Problem {
    pub status: StatusCode,
    pub detail: String,
    /// For programs, where the status is not enough.
    pub reason: Option<&'static str>,
    /// Mistakes in a configuration.
    pub problems: Option<Value>,
    pub retry_after: Option<Duration>,
    /// The detail names files or errors of the system. Only the log and the command line get it.
    pub confidential: bool,
}

impl Problem {
    pub fn new(status: StatusCode, detail: impl Into<String>) -> Self {
        Self {
            status,
            detail: detail.into(),
            reason: None,
            problems: None,
            retry_after: None,
            confidential: false,
        }
    }

    pub fn too_many(detail: impl Into<String>, pause: Duration) -> Self {
        Self {
            retry_after: Some(pause),
            ..Self::new(StatusCode::TOO_MANY_REQUESTS, detail)
        }
    }

    pub fn internal(detail: impl Into<String>) -> Self {
        Self::confidential(StatusCode::INTERNAL_SERVER_ERROR, detail)
    }

    /// The server does not answer.
    pub fn unavailable(detail: impl Into<String>) -> Self {
        Self::confidential(StatusCode::SERVICE_UNAVAILABLE, detail)
    }

    fn confidential(status: StatusCode, detail: impl Into<String>) -> Self {
        Self {
            confidential: true,
            ..Self::new(status, detail)
        }
    }

    /// A refusal by the server.
    pub fn from_core(response: &Response<String>) -> Self {
        let mut content: Value = serde_json::from_str(response.body()).unwrap_or_default();
        let detail = content["error"].as_str().unwrap_or_default().to_owned();
        Self {
            problems: content.get_mut("problems").map(Value::take),
            confidential: response.status().is_server_error(),
            ..Self::new(response.status(), detail)
        }
    }
}

impl IntoResponse for Problem {
    fn into_response(self) -> axum::response::Response {
        let detail = if self.confidential {
            event("failed", &self.detail);
            "this is not possible at the moment, the log of 3lisx admin says why".into()
        } else {
            self.detail
        };
        let mut content = json!({
            "title": self.status.canonical_reason(),
            "status": self.status.as_u16(),
            "detail": detail,
        });
        if let Some(reason) = self.reason {
            content["reason"] = reason.into();
        }
        if let Some(problems) = self.problems {
            content["problems"] = problems;
        }
        let kind = [(header::CONTENT_TYPE, "application/problem+json")];
        let body = format!("{content}\n");
        if self.status == StatusCode::UNAUTHORIZED {
            let scheme = [(header::WWW_AUTHENTICATE, "Bearer")];
            return (self.status, scheme, kind, body).into_response();
        }
        if let Some(pause) = self.retry_after {
            let pause = [(header::RETRY_AFTER, pause.as_secs())];
            return (self.status, pause, kind, body).into_response();
        }
        (self.status, kind, body).into_response()
    }
}
