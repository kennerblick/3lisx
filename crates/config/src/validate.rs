use std::{
    collections::{HashMap, HashSet},
    fmt,
    net::IpAddr,
    path::Path,
};

use http::Uri;

use crate::{Config, Listener, Protocol, Route, SCHEMA_VERSION, Site, TlsProfile};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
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
struct Report(Vec<Problem>);

impl Report {
    fn error(&mut self, at: impl Into<String>, message: impl Into<String>) {
        self.push(Severity::Error, at.into(), message.into());
    }

    fn warn(&mut self, at: impl Into<String>, message: impl Into<String>) {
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

type Names<'a> = HashMap<&'a str, usize>;

/// Checks everything that can be decided from the configuration alone and
/// returns all problems, not just the first one.
pub fn validate(config: &Config) -> Vec<Problem> {
    let mut report = Report::default();
    if config.version != SCHEMA_VERSION {
        // Other checks would judge the file by the wrong rules.
        report.error(
            "version",
            format!(
                "unsupported schema version {}, this build supports {SCHEMA_VERSION}",
                config.version
            ),
        );
        return report.0;
    }

    let listeners = names(
        &mut report,
        "listener",
        config.listeners.iter().map(|l| &l.name),
    );
    let certificates = names(
        &mut report,
        "certificate",
        config.certificates.iter().map(|c| &c.name),
    );
    let upstreams = names(
        &mut report,
        "upstream",
        config.upstreams.iter().map(|u| &u.name),
    );

    check_listeners(&mut report, &config.listeners);
    for (i, certificate) in config.certificates.iter().enumerate() {
        for (field, path) in [("chain", &certificate.chain), ("key", &certificate.key)] {
            check_absolute(&mut report, format!("certificate[{i}].{field}"), path);
        }
    }
    for (i, upstream) in config.upstreams.iter().enumerate() {
        check_servers(
            &mut report,
            &format!("upstream[{i}].servers"),
            &upstream.servers,
        );
    }

    // (listener index, lower-case host) -> where it was first used
    let mut hosts = HashMap::new();
    for (i, site) in config.sites.iter().enumerate() {
        let at = format!("site[{i}]");
        check_hosts(&mut report, &at, &site.hosts);
        check_site_listeners(&mut report, &at, site, config, &listeners, &mut hosts);
        if let Some(name) = &site.certificate
            && !certificates.contains_key(name.as_str())
        {
            report.error(
                format!("{at}.certificate"),
                format!("unknown certificate {name:?}"),
            );
        }
        check_routes(&mut report, &at, &site.routes, &upstreams);
    }
    report.0
}

/// Reports invalid and duplicate names and returns name -> index.
fn names<'a>(
    report: &mut Report,
    kind: &str,
    items: impl Iterator<Item = &'a String>,
) -> Names<'a> {
    let mut seen = HashMap::new();
    for (i, name) in items.enumerate() {
        let at = format!("{kind}[{i}].name");
        let valid = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
        if name.is_empty() || !name.bytes().all(valid) {
            report.error(
                &at,
                format!("invalid name {name:?}, use letters, digits, '-', '_' and '.'"),
            );
        }
        if let Some(first) = seen.get(name.as_str()) {
            report.error(
                at,
                format!("duplicate name {name:?}, already used by {kind}[{first}]"),
            );
        } else {
            seen.insert(name.as_str(), i);
        }
    }
    seen
}

fn check_listeners(report: &mut Report, listeners: &[Listener]) {
    if listeners.is_empty() {
        report.error("listener", "at least one listener is required");
    }
    for (i, listener) in listeners.iter().enumerate() {
        if listener.address.port() == 0 {
            report.error(format!("listener[{i}].address"), "port 0 is not allowed");
        }
        for (j, other) in listeners[..i].iter().enumerate() {
            if overlaps(listener, other) {
                report.error(
                    format!("listener[{i}].address"),
                    format!(
                        "{} conflicts with listener[{j}] ({})",
                        listener.address, other.address
                    ),
                );
            }
        }
        let at = format!("listener[{i}].tls_profile");
        match (listener.protocol, listener.tls_profile) {
            (Protocol::Http, Some(_)) => {
                report.error(at, "only valid for protocol \"https\"");
            }
            (Protocol::Https, Some(TlsProfile::Compatibility)) => report.warn(
                at,
                "\"compatibility\" enables TLS 1.2, whose key exchange is never post-quantum safe",
            ),
            (Protocol::Https, Some(TlsProfile::Strict)) => report.warn(
                at,
                "\"strict\" locks out all clients without hybrid post-quantum key exchange",
            ),
            _ => {}
        }
    }
}

/// Same port and same or wildcard address. IPv6 sockets are to be bound
/// v6-only (docs/ARCHITECTURE.md), so `[::]` and `0.0.0.0` do not collide.
fn overlaps(a: &Listener, b: &Listener) -> bool {
    // `::ffff:a.b.c.d` is the IPv4 address it wraps.
    let (x, y) = (a.address.ip().to_canonical(), b.address.ip().to_canonical());
    a.address.port() == b.address.port()
        && x.is_ipv4() == y.is_ipv4()
        && (x == y || x.is_unspecified() || y.is_unspecified())
}

fn check_absolute(report: &mut Report, at: String, path: &str) {
    // Not Path::is_absolute: 3lisx targets Linux, but a configuration must
    // validate the same way on every developer machine.
    if !path.starts_with('/') || path.contains('\0') {
        report.error(at, format!("{path:?} is not an absolute path"));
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
        if servers[..j].contains(server) {
            report.error(format!("{at}[{j}]"), "duplicate server");
        }
    }
}

/// Never echoes the value: it may contain credentials by mistake.
fn check_server(server: &str) -> Result<(), String> {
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

fn check_hosts(report: &mut Report, at: &str, hosts: &[String]) {
    if hosts.is_empty() {
        report.error(format!("{at}.hosts"), "at least one host is required");
    }
    for (j, host) in hosts.iter().enumerate() {
        if let Err(message) = check_host(host) {
            report.error(format!("{at}.hosts[{j}]"), message);
        }
    }
}

fn check_host(host: &str) -> Result<(), String> {
    let name = host.strip_prefix("*.").unwrap_or(host);
    let label_ok = |label: &str| {
        (1..=63).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    if name.parse::<IpAddr>().is_ok() {
        return Err(format!(
            "{host:?} is an IP address, a host name is required"
        ));
    }
    if name.len() > 253 || !name.split('.').all(label_ok) {
        return Err(format!(
            "invalid host name {host:?} (wildcards only as leading \"*.\", \
             international names in punycode)"
        ));
    }
    Ok(())
}

fn check_site_listeners(
    report: &mut Report,
    at: &str,
    site: &Site,
    config: &Config,
    listeners: &Names,
    hosts: &mut HashMap<(usize, String), String>,
) {
    if site.listeners.is_empty() {
        report.error(
            format!("{at}.listeners"),
            "at least one listener is required",
        );
    }
    let mut needs_certificate = false;
    for (j, name) in site.listeners.iter().enumerate() {
        let here = format!("{at}.listeners[{j}]");
        if site.listeners[..j].contains(name) {
            report.error(here, format!("duplicate listener {name:?}"));
            continue;
        }
        let Some(&index) = listeners.get(name.as_str()) else {
            report.error(here, format!("unknown listener {name:?}"));
            continue;
        };
        match config.listeners[index].protocol {
            Protocol::Https => needs_certificate = true,
            Protocol::Http => {
                if site.routes.iter().any(|r| r.redirect.is_none()) {
                    report.warn(here, "content is served over unencrypted HTTP");
                }
            }
        }
        for (k, host) in site.hosts.iter().enumerate() {
            let here = format!("{at}.hosts[{k}]");
            let key = (index, host.to_ascii_lowercase());
            if let Some(first) = hosts.get(&key) {
                report.error(
                    here,
                    format!("{host:?} is already served on listener {name:?} by {first}"),
                );
            } else {
                hosts.insert(key, here);
            }
        }
    }
    if needs_certificate && site.certificate.is_none() {
        report.error(
            format!("{at}.certificate"),
            "required because the site uses an https listener",
        );
    }
}

fn check_routes(report: &mut Report, at: &str, routes: &[Route], upstreams: &Names) {
    if routes.is_empty() {
        report.error(format!("{at}.route"), "at least one route is required");
    }
    let mut paths = HashSet::new();
    for (j, route) in routes.iter().enumerate() {
        let at = format!("{at}.route[{j}]");
        if let Err(message) = check_path(&route.path) {
            report.error(format!("{at}.path"), message);
        }
        // "/a" and "/a/" match the same requests.
        if !paths.insert(route.path.trim_end_matches('/')) {
            report.error(
                format!("{at}.path"),
                format!("duplicate path {:?}", route.path),
            );
        }

        let actions = [&route.upstream, &route.root, &route.redirect];
        if actions.iter().filter(|a| a.is_some()).count() != 1 {
            report.error(
                &at,
                "exactly one of \"upstream\", \"root\" and \"redirect\" is required",
            );
        }
        if let Some(name) = &route.upstream
            && !upstreams.contains_key(name.as_str())
        {
            report.error(
                format!("{at}.upstream"),
                format!("unknown upstream {name:?}"),
            );
        }
        if let Some(root) = &route.root {
            check_absolute(report, format!("{at}.root"), root);
        }
        if let Some(target) = &route.redirect
            && !is_redirect_target(target)
        {
            report.error(
                format!("{at}.redirect"),
                format!("{target:?} is not an absolute http(s) URL"),
            );
        }
    }
}

fn is_redirect_target(target: &str) -> bool {
    let example = target
        .replace("{host}", "example.com")
        .replace("{uri}", "/");
    // Uri rejects control characters, so no header injection.
    !example.contains(['{', '}'])
        && example.parse::<Uri>().is_ok_and(|uri| {
            matches!(uri.scheme_str(), Some("http" | "https"))
                && uri.host().is_some_and(|host| !host.is_empty())
        })
}

/// Only paths that are already in normal form, so that a route can never
/// differ from the normalised request path it is compared with.
fn check_path(path: &str) -> Result<(), String> {
    let normal = path.starts_with('/')
        && !path.contains("//")
        && path.split('/').all(|s| s != "." && s != "..")
        && path
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"?#%\\".contains(&b));
    if normal {
        Ok(())
    } else {
        Err(format!(
            "invalid path {path:?}: must start with '/' and contain no '//', '.' or '..' \
             segments and no '?', '#', '%' or '\\'"
        ))
    }
}

/// Checks that referenced files exist and that private keys are not exposed to
/// other users. Contents are not inspected.
pub fn check_files(config: &Config) -> Vec<Problem> {
    let mut report = Report::default();
    for (i, certificate) in config.certificates.iter().enumerate() {
        let at = format!("certificate[{i}]");
        check_file(
            &mut report,
            format!("{at}.chain"),
            &certificate.chain,
            false,
        );
        check_file(&mut report, format!("{at}.key"), &certificate.key, true);
    }
    for (i, site) in config.sites.iter().enumerate() {
        for (j, route) in site.routes.iter().enumerate() {
            if let Some(root) = &route.root
                && !Path::new(root).is_dir()
            {
                report.error(
                    format!("site[{i}].route[{j}].root"),
                    format!("{root:?} is not an accessible directory"),
                );
            }
        }
    }
    report.0
}

fn check_file(report: &mut Report, at: String, path: &str, private: bool) {
    match std::fs::metadata(path) {
        Err(e) => report.error(at, format!("cannot access {path:?}: {e}")),
        Ok(meta) if !meta.is_file() => report.error(at, format!("{path:?} is not a regular file")),
        Ok(meta) if private && exposed(&meta) => report.error(
            at,
            format!("private key {path:?} is accessible to all users, run chmod o= on it"),
        ),
        Ok(_) => {}
    }
}

/// Group access is allowed: `root:elisx 0640` is a common, sound setup.
#[cfg(unix)]
fn exposed(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o007 != 0
}

#[cfg(not(unix))]
fn exposed(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests;
