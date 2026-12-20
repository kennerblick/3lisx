mod certificates;
mod headers;
mod hosts;
mod internal;
mod listeners;
mod log;
mod login;
mod routes;
mod scripts;
mod servers;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use self::{
    certificates::check_certificates,
    headers::check_headers,
    hosts::{check_hosts, check_site_listeners},
    internal::check_internal_addresses,
    listeners::check_listeners,
    log::check_logs,
    login::{check_login, check_site_login},
    routes::check_routes,
    scripts::check_scripts,
    servers::check_upstream,
};
pub use self::{
    hosts::check_host,
    login::{check_login_header, check_login_page, plain_name},
    routes::check_path,
    scripts::check_start_page,
    servers::check_server,
};
use crate::{Config, Limits, Problem, RequestLimit, SCHEMA_VERSION, problem::Report};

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
        config.listeners.iter().map(|l| Some(&l.name)),
    );
    let certificates = names(
        &mut report,
        "certificate",
        config.certificates.iter().map(|c| Some(&c.name)),
    );
    let upstreams = names(
        &mut report,
        "upstream",
        config.upstreams.iter().map(|u| Some(&u.name)),
    );
    let logins = names(
        &mut report,
        "login",
        config.logins.iter().map(|l| Some(&l.name)),
    );
    names(
        &mut report,
        "site",
        config.sites.iter().map(|s| s.name.as_ref()),
    );

    check_listeners(&mut report, &config.listeners);
    check_internal_addresses(&mut report, config);
    check_limits(&mut report, &config.limits);
    check_logs(&mut report, config);
    check_certificates(&mut report, config);
    for (i, upstream) in config.upstreams.iter().enumerate() {
        check_upstream(&mut report, &format!("upstream[{i}]"), upstream);
    }
    for (i, login) in config.logins.iter().enumerate() {
        check_login(
            &mut report,
            &format!("login[{i}]"),
            login,
            config,
            &upstreams,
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
        check_site_login(&mut report, &at, site, config, &logins);
        if let Some(limit) = &site.limit {
            check_request_limit(&mut report, &at, limit);
        }
        if site.max_body_mib == Some(0) {
            report.error(format!("{at}.max_body_mib"), "must be at least 1");
        }
        check_headers(&mut report, &at, &site.headers);
        check_routes(&mut report, &at, &site.routes, &upstreams);
        check_scripts(&mut report, &at, site, config);
    }
    report.0
}

/// Reports invalid and duplicate names and returns name -> index.
fn names<'a>(
    report: &mut Report,
    kind: &str,
    items: impl Iterator<Item = Option<&'a String>>,
) -> Names<'a> {
    let mut seen = HashMap::new();
    for (i, name) in items.enumerate() {
        let Some(name) = name else { continue };
        let at = format!("{kind}[{i}].name");
        let valid = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
        // Programs would remove "." and ".." from the address of a site.
        if name.trim_matches('.').is_empty() || !name.bytes().all(valid) {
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

fn check_limits(report: &mut Report, limits: &Limits) {
    let handshakes = usize::try_from(limits.handshakes_per_client).unwrap_or(usize::MAX);
    for (field, value) in [
        ("connections_per_client", limits.connections_per_client),
        ("handshakes_per_client", handshakes),
        ("requests", limits.requests),
        ("requests_per_client", limits.requests_per_client),
    ] {
        if value == 0 {
            report.error(format!("limits.{field}"), "must be at least 1");
        }
    }
}

fn check_request_limit(report: &mut Report, at: &str, limit: &RequestLimit) {
    for (field, value) in [
        ("requests_per_second", limit.requests_per_second),
        ("burst", limit.burst),
    ] {
        if value == 0 {
            report.error(format!("{at}.limit.{field}"), "must be at least 1");
        }
    }
}

fn check_absolute(report: &mut Report, at: String, path: &str) {
    // Not Path::is_absolute: 3lisx targets Linux, but a configuration must
    // validate the same way on every developer machine.
    if !path.starts_with('/') || path.contains('\0') {
        report.error(at, format!("{path:?} is not an absolute path"));
    }
}
