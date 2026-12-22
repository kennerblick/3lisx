//! What happens is logged in two ways: `event` for the server itself, and a `Record` for each
//! request. `logs` decides where a record goes, `format` turns it into a line without what
//! `redact` hides, and `writer` writes it in a thread of its own.

mod format;
mod logs;
pub(crate) mod redact;
#[cfg(test)]
pub mod tests;
mod writer;

use std::{error::Error, net::IpAddr, sync::Arc, time::Duration};

use hyper::{
    Request,
    header::{REFERER, USER_AGENT},
};
use serde::Serialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::time::Instant;

use crate::{
    backend::Slot,
    clients::Admission,
    handler::{Origin, TOO_MANY_REQUESTS},
    limits::Limit,
    listener::Listener,
    metrics::{Finished, Metrics},
    pace::MinRate,
};

pub use logs::{HandshakeFailure, Logs, Tls};
use redact::{redact, redact_address};
use writer::STDOUT;
pub use writer::lost_lines;

/// Logs something that is not a request. Never waits.
pub fn event(event: &str, detail: impl std::fmt::Display) {
    STDOUT.write(
        serde_json::json!({
            "time": now(),
            "event": event,
            "detail": detail.to_string(),
        })
        .to_string()
        .into(),
    );
}

/// Waits until all events are written. Needed before the process ends.
pub fn flush() {
    STDOUT.flush();
}

/// The message of an error followed by those of its causes.
pub fn with_causes(error: &dyn Error) -> String {
    let mut message = error.to_string();
    let mut cause = error.source();
    while let Some(inner) = cause {
        message = format!("{message}: {inner}");
        cause = inner.source();
    }
    message
}

/// Longer texts are cut off in the log, so that nobody can fill the disk with few requests.
const LONGEST_ADDRESS: usize = 4096;
const LONGEST_HEADER: usize = 1024;
const LONGEST_HOST: usize = 255;

/// One log line per request, written when the record is dropped. This way
/// requests that end early are logged too.
#[derive(Serialize)]
pub struct Record {
    time: String,
    client: IpAddr,
    listener: String,
    #[serde(flatten)]
    tls: Option<Tls>,
    protocol: String,
    method: String,
    pub host: Option<String>,
    path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    query: Option<String>,
    /// For the metrics, the host says more.
    #[serde(skip)]
    pub site: String,
    pub upstream: Option<String>,
    pub status: Option<u16>,
    /// `hit` or `miss` on sites with a cache.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache: Option<&'static str>,
    pub bytes: u64,
    duration_ms: u64,
    /// False if the response did not reach its end.
    pub complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    referer: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    user_agent: Option<String>,
    #[serde(skip)]
    pub log_query: bool,
    /// How fast the client has to be.
    #[serde(skip)]
    pub min_rate: MinRate,
    /// How long the backend may be silent within the answer, if longer than usual.
    #[serde(skip)]
    pub idle: Duration,
    /// Whether the route needs a login, so that the answer is only for this client.
    #[serde(skip)]
    pub is_personal: bool,
    /// What the request takes up until it ends.
    #[serde(skip)]
    pub admission: Option<Admission>,
    #[serde(skip)]
    pub slot: Option<Slot>,
    #[serde(skip)]
    started: Instant,
    #[serde(skip)]
    metrics: Metrics,
    #[serde(skip)]
    logs: Arc<Logs>,
}

impl Record {
    pub fn new<B>(request: &Request<B>, origin: &Origin, listener: &Listener) -> Self {
        let uri = request.uri();
        let header = |name| {
            let value = request.headers().get(name)?;
            Some(shortened(value.as_bytes(), LONGEST_HEADER))
        };
        let query = uri.query();
        Self {
            time: now(),
            client: origin.client.to_canonical(),
            listener: listener.name.clone(),
            tls: origin.tls,
            protocol: format!("{:?}", request.version()),
            method: shortened(request.method().as_str().as_bytes(), LONGEST_HOST),
            host: None,
            path: shortened(uri.path().as_bytes(), LONGEST_ADDRESS),
            query: query.map(|query| shortened(query.as_bytes(), LONGEST_ADDRESS)),
            site: String::new(),
            upstream: None,
            status: None,
            cache: None,
            bytes: 0,
            duration_ms: 0,
            complete: false,
            error: None,
            referer: header(REFERER),
            user_agent: header(USER_AGENT),
            log_query: true,
            min_rate: MinRate::default(),
            idle: Duration::ZERO,
            is_personal: false,
            admission: None,
            slot: None,
            started: Instant::now(),
            metrics: listener.metrics.clone(),
            logs: listener.logs.clone(),
        }
    }

    pub fn limited(&self, limit: Limit) {
        self.metrics.limited(limit);
    }

    /// Queries can contain secrets, also the one of the page before.
    fn hide_secrets(&mut self) {
        if self.log_query {
            self.query = self.query.as_deref().map(redact);
            self.referer = self.referer.as_deref().map(redact_address);
        } else {
            self.query = None;
            if let Some(referer) = &mut self.referer {
                referer.truncate(referer.find('?').unwrap_or(referer.len()));
            }
        }
    }

    fn is_limited(&self) -> bool {
        self.error.as_deref() == Some(TOO_MANY_REQUESTS)
    }
}

fn shortened(text: &[u8], most: usize) -> String {
    match text.get(..most) {
        Some(start) if text.len() > most => format!("{}...", String::from_utf8_lossy(start)),
        _ => String::from_utf8_lossy(text).into_owned(),
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        let duration = self.started.elapsed();
        self.duration_ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        if let Some(host) = &mut self.host
            && host.len() > LONGEST_HOST
        {
            *host = shortened(host.as_bytes(), LONGEST_HOST);
        }
        self.hide_secrets();
        self.logs.request(self);
        self.metrics.count(&Finished {
            listener: &self.listener,
            site: &self.site,
            upstream: self.upstream.as_deref().unwrap_or_default(),
            status: self.status,
            cache: self.cache,
            bytes: self.bytes,
            duration,
        });
    }
}

fn now() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}
