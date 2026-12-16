use std::{
    error::Error,
    io::Write,
    net::IpAddr,
    pin::Pin,
    sync::Arc,
    task::{Context, Poll, ready},
};

use hyper::{
    Request,
    body::{Body, Buf, Frame, SizeHint},
};
use serde::Serialize;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};
use tokio::time::Instant;

use crate::{
    activity::Activity,
    listener::Listener,
    metrics::{Finished, Metrics},
};

/// Logs something that is not a request.
pub fn event(event: &str, detail: impl std::fmt::Display) {
    write(&serde_json::json!({
        "time": now(),
        "event": event,
        "detail": detail.to_string(),
    }));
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

/// One log line per request, written when the record is dropped. This way
/// requests that end early are logged too.
#[derive(Serialize)]
pub struct Record {
    time: String,
    client: IpAddr,
    listener: String,
    protocol: String,
    method: String,
    pub host: Option<String>,
    path: String,
    /// For the metrics, the host says more.
    #[serde(skip)]
    pub site: String,
    pub upstream: Option<String>,
    pub status: Option<u16>,
    /// `hit` or `miss` on sites with a cache.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache: Option<&'static str>,
    bytes: u64,
    duration_ms: u64,
    /// False if the response did not reach its end.
    complete: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip)]
    started: Instant,
    #[serde(skip)]
    metrics: Metrics,
}

impl Record {
    pub fn new<B>(request: &Request<B>, client: IpAddr, listener: &Listener) -> Self {
        Self {
            time: now(),
            client: client.to_canonical(),
            listener: listener.name.clone(),
            protocol: format!("{:?}", request.version()),
            method: request.method().to_string(),
            host: None,
            path: request.uri().path().into(),
            site: String::new(),
            upstream: None,
            status: None,
            cache: None,
            bytes: 0,
            duration_ms: 0,
            complete: false,
            error: None,
            started: Instant::now(),
            metrics: listener.metrics.clone(),
        }
    }
}

impl Drop for Record {
    fn drop(&mut self) {
        let duration = self.started.elapsed();
        self.duration_ms = u64::try_from(duration.as_millis()).unwrap_or(u64::MAX);
        write(self);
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

/// A response body that completes the record of its request.
pub struct LoggedBody<B: Body> {
    body: B,
    activity: Arc<Activity>,
    record: Record,
}

impl<B: Body> LoggedBody<B> {
    pub fn new(body: B, activity: Arc<Activity>, record: Record) -> Self {
        activity.touch();
        Self {
            body,
            activity,
            record,
        }
    }
}

impl<B: Body + Unpin> Body for LoggedBody<B> {
    type Data = B::Data;
    type Error = B::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<B::Data>, B::Error>>> {
        let frame = ready!(Pin::new(&mut self.body).poll_frame(cx));
        self.activity.touch();
        match &frame {
            Some(Ok(frame)) => {
                let bytes = frame.data_ref().map_or(0, Buf::remaining);
                self.record.bytes += u64::try_from(bytes).unwrap_or(u64::MAX);
            }
            Some(Err(_)) => {}
            None => self.record.complete = true,
        }
        Poll::Ready(frame)
    }

    fn is_end_stream(&self) -> bool {
        self.body.is_end_stream()
    }

    fn size_hint(&self) -> SizeHint {
        self.body.size_hint()
    }
}

impl<B: Body> Drop for LoggedBody<B> {
    fn drop(&mut self) {
        self.record.complete |= self.body.is_end_stream();
    }
}

fn now() -> String {
    OffsetDateTime::now_utc()
        .format(&Rfc3339)
        .unwrap_or_default()
}

/// A closed standard output must not stop the server, so errors are ignored.
fn write(entry: &impl Serialize) {
    if let Ok(mut line) = serde_json::to_vec(entry) {
        line.push(b'\n');
        let _ = std::io::stdout().lock().write_all(&line);
    }
}
