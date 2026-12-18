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
    /// How many requests may ask the same login server at once, others wait.
    pub login_questions: usize,
    /// How long a server is skipped after a failed connection.
    pub backend_pause: Duration,
    /// Longest time without any progress on a connection.
    pub idle: Duration,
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
            streams_per_connection: 100,
            tls_handshake: Duration::from_secs(10),
            request_header: Duration::from_secs(30),
            backend_connect: Duration::from_secs(5),
            backend_response: Duration::from_secs(60),
            backend_check: Duration::from_secs(5),
            login_questions: 128,
            backend_pause: Duration::from_secs(10),
            idle: Duration::from_secs(75),
            websocket_idle: Duration::from_secs(600),
            shutdown: Duration::from_secs(30),
        }
    }
}
