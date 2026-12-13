use std::fmt;

use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    pub severity: Severity,
    /// Where in the configuration, e.g. `site[0].hosts[1]`.
    pub at: String,
    pub message: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let severity = match self.severity {
            Severity::Error => "error",
            Severity::Warning => "warning",
        };
        write!(f, "{severity}: {}: {}", self.at, self.message)
    }
}

#[derive(Default)]
pub(crate) struct Report(pub(crate) Vec<Problem>);

impl Report {
    pub(crate) fn error(&mut self, at: impl Into<String>, message: impl Into<String>) {
        self.push(Severity::Error, at.into(), message.into());
    }

    pub(crate) fn warn(&mut self, at: impl Into<String>, message: impl Into<String>) {
        self.push(Severity::Warning, at.into(), message.into());
    }

    fn push(&mut self, severity: Severity, at: String, message: String) {
        self.0.push(Problem {
            severity,
            at,
            message,
        });
    }
}
