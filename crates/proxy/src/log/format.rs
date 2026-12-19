use std::{fmt::Write, net::IpAddr};

use time::OffsetDateTime;

use super::Record;

/// NGINX logs this if the client left before there was an answer.
const CLIENT_LEFT: u16 = 499;

/// The line that NGINX and Apache call `combined`.
pub fn combined(record: &Record, now: OffsetDateTime) -> String {
    let path = escaped(&record.path);
    let query = match &record.query {
        Some(query) => format!("?{}", escaped(query)),
        None => String::new(),
    };
    format!(
        "{} - - [{}] \"{} {path}{query} {}\" {} {} \"{}\" \"{}\"",
        record.client,
        local_time(now),
        escaped(&record.method),
        record.protocol,
        record.status.unwrap_or(CLIENT_LEFT),
        record.bytes,
        escaped_or_dash(record.referer.as_deref()),
        escaped_or_dash(record.user_agent.as_deref()),
    )
}

/// Contains nothing that a client has chosen: programs look for `client:` in this line
/// and block the address that follows.
pub fn limited(record: &Record, now: OffsetDateTime) -> String {
    format!(
        "{} [error] limiting requests, excess: 1.000 by zone \"{}\", client: {}",
        error_time(now),
        escaped(&record.site),
        record.client,
    )
}

/// `reason` comes from the TLS library, not from the client.
pub fn handshake_failed(reason: &str, client: IpAddr, now: OffsetDateTime) -> String {
    let reason = escaped(reason).replace(['(', ')'], "");
    format!(
        "{} [info] SSL_do_handshake() failed (SSL: error:SSL routines::{reason}) while SSL \
         handshaking, client: {client}",
        error_time(now),
    )
}

/// `18/Dec/2026:09:05:00 +0100`
fn local_time(time: OffsetDateTime) -> String {
    let (hours, minutes, _) = time.offset().as_hms();
    let sign = if time.offset().is_negative() {
        '-'
    } else {
        '+'
    };
    format!(
        "{:02}/{:.3}/{}:{:02}:{:02}:{:02} {sign}{:02}{:02}",
        time.day(),
        time.month().to_string(),
        time.year(),
        time.hour(),
        time.minute(),
        time.second(),
        hours.unsigned_abs(),
        minutes.unsigned_abs(),
    )
}

/// `2026/12/18 09:05:00`
fn error_time(time: OffsetDateTime) -> String {
    format!(
        "{}/{:02}/{:02} {:02}:{:02}:{:02}",
        time.year(),
        u8::from(time.month()),
        time.day(),
        time.hour(),
        time.minute(),
        time.second(),
    )
}

fn escaped_or_dash(text: Option<&str>) -> String {
    match text {
        None | Some("") => "-".into(),
        Some(text) => escaped(text),
    }
}

/// As NGINX does: no quotes, control characters or bytes outside of ASCII remain.
fn escaped(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'"' | b'\\' | ..0x20 | 0x7f.. => drop(write!(result, "\\x{byte:02X}")),
            _ => result.push(char::from(byte)),
        }
    }
    result
}
