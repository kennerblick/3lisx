use http::{
    Uri,
    uri::{Authority, PathAndQuery},
};

use crate::{Check, Upstream, problem::Report};

const LONGEST_INTERVAL: u64 = 3600;
/// Of the operating system, for the path of a socket.
const LONGEST_SOCKET: usize = 107;

pub(super) fn check_upstream(report: &mut Report, at: &str, upstream: &Upstream) {
    check_servers(report, &format!("{at}.servers"), &upstream.servers);
    if upstream.max_requests == Some(0) {
        report.error(format!("{at}.max_requests"), "must be at least 1");
    }
    if let Some(check) = &upstream.check {
        check_check(report, &format!("{at}.check"), check);
        if upstream.speaks_fastcgi() {
            let message = "not possible for servers that speak FastCGI";
            report.error(format!("{at}.check"), message);
        }
    }
}

fn check_check(report: &mut Report, at: &str, check: &Check) {
    check_request_path(report, format!("{at}.path"), &check.path);
    if !(200..=599).contains(&check.status) {
        report.error(format!("{at}.status"), "must be between 200 and 599");
    }
    if !(1..=LONGEST_INTERVAL).contains(&check.interval_seconds) {
        report.error(
            format!("{at}.interval_seconds"),
            format!("must be between 1 and {LONGEST_INTERVAL}"),
        );
    }
}

/// A path that 3lisx itself asks for, with or without a query.
pub(super) fn check_request_path(report: &mut Report, at: String, path: &str) {
    let is_path = path.starts_with('/') && !path.contains('#');
    if !is_path || path.parse::<PathAndQuery>().is_err() {
        report.error(
            at,
            format!("invalid path {path:?}: must start with '/' and contain no '#'"),
        );
    }
}

fn check_servers(report: &mut Report, at: &str, servers: &[String]) {
    if servers.is_empty() {
        report.error(at, "at least one server is required");
    }
    for (j, server) in servers.iter().enumerate() {
        if let Err(message) = check_server(server) {
            report.error(format!("{at}[{j}]"), message);
        }
        if server.starts_with("fastcgi://") != servers[0].starts_with("fastcgi://") {
            let message = "FastCGI and HTTP are not possible in the same upstream";
            report.error(format!("{at}[{j}]"), message);
        }
        if servers[..j].contains(server) {
            report.error(format!("{at}[{j}]"), "duplicate server");
        }
    }
}

fn check_socket(socket: &str) -> Result<(), String> {
    if socket.starts_with('/') {
        let is_usual = socket.bytes().all(|b| b.is_ascii_graphic());
        return match is_usual && socket.len() <= LONGEST_SOCKET && !socket.ends_with('/') {
            true => Ok(()),
            false => Err(format!(
                "invalid path of a socket, at most {LONGEST_SOCKET} ASCII characters are possible"
            )),
        };
    }
    let address = socket.parse::<Authority>().ok();
    let is_complete = |a: &Authority| {
        !a.as_str().contains('@') && !a.host().is_empty() && a.port_u16().is_some_and(|p| p != 0)
    };
    match address.is_some_and(|address| is_complete(&address)) {
        true => Ok(()),
        false => Err("must be fastcgi://host:port or fastcgi:///path/of/socket".into()),
    }
}

/// Never echoes the value: it may contain credentials by mistake.
pub fn check_server(server: &str) -> Result<(), String> {
    if let Some(socket) = server.strip_prefix("fastcgi://") {
        return check_socket(socket);
    }
    let uri: Uri = server
        .parse()
        .map_err(|e| format!("invalid server URL: {e}"))?;
    if !matches!(uri.scheme_str(), Some("http" | "https")) {
        return Err("server must start with http://, https:// or fastcgi://".into());
    }
    if uri.authority().is_some_and(|a| a.as_str().contains('@')) {
        return Err("credentials in server URLs are not allowed".into());
    }
    if server.ends_with('/') || uri.path_and_query().is_some_and(|p| p.as_str() != "/") {
        return Err("server must not contain a path or query".into());
    }
    if uri.host().is_none_or(str::is_empty) || uri.port_u16().is_none_or(|p| p == 0) {
        return Err("server needs a host and an explicit port".into());
    }
    Ok(())
}
