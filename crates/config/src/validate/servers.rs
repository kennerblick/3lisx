use http::Uri;

use crate::problem::Report;

pub(super) fn check_servers(report: &mut Report, at: &str, servers: &[String]) {
    if servers.is_empty() {
        report.error(at, "at least one server is required");
    }
    for (j, server) in servers.iter().enumerate() {
        if let Err(message) = check_server(server) {
            report.error(format!("{at}[{j}]"), message);
        }
        if servers[..j].contains(server) {
            report.error(format!("{at}[{j}]"), "duplicate server");
        }
    }
}

/// Never echoes the value: it may contain credentials by mistake.
pub(super) fn check_server(server: &str) -> Result<(), String> {
    let uri: Uri = server
        .parse()
        .map_err(|e| format!("invalid server URL: {e}"))?;
    if !matches!(uri.scheme_str(), Some("http" | "https")) {
        return Err("server must start with http:// or https://".into());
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
