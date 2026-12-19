use std::time::Duration;

/// Limits against slow or greedy clients and backends. The defaults are
/// documented in docs/ARCHITECTURE.md.
#[derive(Debug, Clone)]
pub struct Limits {
    pub connections: usize,
    pub header_bytes: usize,
    pub streams_per_connection: u32,
    pub tls_handshake: Duration,
    pub request_header: Duration,
    pub backend_connect: Duration,
    /// Longest silence of a backend before its response starts.
    pub backend_response: Duration,
    /// Longest wait for the answer to a check.
    pub backend_check: Duration,
    /// Longest wait until a backend has time for a request, see `max_requests`.
    pub backend_wait: Duration,
    /// How long a server is skipped after a failed connection.
    pub backend_pause: Duration,
    /// Longest time without any progress on a connection.
    pub idle: Duration,
    /// How far a client may fall behind `min_client_rate`.
    pub client_patience: Duration,
    /// The same for a WebSocket connection.
    pub websocket_idle: Duration,
    /// Time for running requests to finish after a stop signal.
    pub shutdown: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections: 10_000,
            header_bytes: 64 * 1024,
            streams_per_connection: 32,
            tls_handshake: Duration::from_secs(10),
            request_header: Duration::from_secs(30),
            backend_connect: Duration::from_secs(5),
            backend_response: Duration::from_secs(60),
            backend_check: Duration::from_secs(5),
            backend_wait: Duration::from_secs(10),
            backend_pause: Duration::from_secs(10),
            idle: Duration::from_secs(75),
            client_patience: Duration::from_secs(45),
            websocket_idle: Duration::from_secs(600),
            shutdown: Duration::from_secs(30),
        }
    }
}

/// A limit that a client has reached, for the metrics.
#[derive(Debug, Clone, Copy)]
pub enum Limit {
    Handshakes,
    RequestRate,
    RequestsOfClient,
    Requests,
    BackendFull,
    BackendWait,
    SlowUpload,
    SlowDownload,
}

impl Limit {
    pub const ALL: [Self; 8] = [
        Self::Handshakes,
        Self::RequestRate,
        Self::RequestsOfClient,
        Self::Requests,
        Self::BackendFull,
        Self::BackendWait,
        Self::SlowUpload,
        Self::SlowDownload,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Handshakes => "handshakes_per_client",
            Self::RequestRate => "request_rate",
            Self::RequestsOfClient => "requests_per_client",
            Self::Requests => "requests",
            Self::BackendFull => "backend_full",
            Self::BackendWait => "backend_wait",
            Self::SlowUpload => "slow_upload",
            Self::SlowDownload => "slow_download",
        }
    }
}
