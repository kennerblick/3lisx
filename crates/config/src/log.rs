use serde::{Deserialize, Serialize};

/// One place where requests are logged (ADR-0037). Without any, all of them go to the
/// standard output as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Log {
    #[serde(default)]
    pub format: LogFormat,
    /// Absolute path, ends with `.log`. The standard output when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Only requests to these hosts, written as in their site. Everything when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LogFormat {
    #[default]
    Json,
    /// As `combined` of NGINX and Apache.
    Combined,
    /// Requests above a limit and failed TLS handshakes, as in the `error.log` of NGINX.
    Errors,
}
