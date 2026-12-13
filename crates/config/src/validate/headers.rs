use std::collections::{BTreeMap, HashSet};

use http::{HeaderName, HeaderValue};

use crate::problem::Report;

/// 3lisx sets these itself. Wrong ones would break the connection.
const RESERVED: [&str; 9] = [
    "connection",
    "content-length",
    "date",
    "keep-alive",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];

pub(super) fn check_headers(report: &mut Report, at: &str, headers: &BTreeMap<String, String>) {
    let mut seen = HashSet::new();
    for (name, value) in headers {
        let here = format!("{at}.headers.{name}");
        let Ok(known) = name.parse::<HeaderName>() else {
            report.error(here, format!("invalid header name {name:?}"));
            continue;
        };
        if RESERVED.contains(&known.as_str()) {
            report.error(&here, "is set by 3lisx and cannot be changed");
        }
        if HeaderValue::from_str(value).is_err() || value.trim() != value {
            report.error(
                &here,
                "invalid value, use visible ASCII characters without spaces around them",
            );
        }
        if !seen.insert(known) {
            report.error(here, "duplicate header, upper and lower case are the same");
        }
    }
}
