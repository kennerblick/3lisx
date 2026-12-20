use std::collections::{HashMap, HashSet};

use http::{HeaderName, Uri};

use super::{Names, servers::check_request_path};
use crate::{Config, Login, Protocol, Scope, Site, problem::Report};

/// Set by 3lisx or needed for the connection, so no login may decide about them.
const RESERVED: [&str; 28] = [
    "authorization",
    "connection",
    "content-encoding",
    "content-length",
    "content-type",
    "cookie",
    "expect",
    "forwarded",
    "host",
    "proxy-authorization",
    "proxy-connection",
    "set-cookie",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-method",
    "x-forwarded-port",
    "x-forwarded-prefix",
    "x-forwarded-proto",
    "x-forwarded-uri",
    "x-original-method",
    "x-original-uri",
    "x-original-url",
    "x-real-ip",
    "x-rewrite-url",
];

pub(super) fn check_login(
    report: &mut Report,
    at: &str,
    login: &Login,
    config: &Config,
    upstreams: &Names,
) {
    let index = upstreams.get(login.upstream.as_str());
    if index.is_some_and(|i| config.upstreams[*i].speaks_fastcgi()) {
        let message = "a login needs an upstream that speaks HTTP";
        report.error(format!("{at}.upstream"), message);
    }
    if !upstreams.contains_key(login.upstream.as_str()) {
        report.error(
            format!("{at}.upstream"),
            format!("unknown upstream {:?}", login.upstream),
        );
    }
    check_request_path(report, format!("{at}.path"), &login.path);
    if !(1..=30).contains(&login.timeout_seconds) {
        let message = "must be between 1 and 30";
        report.error(format!("{at}.timeout_seconds"), message);
    }
    if let Some(target) = &login.redirect
        && let Err(message) = check_login_page(target)
    {
        report.error(format!("{at}.redirect"), message);
    }

    let mut seen = HashSet::new();
    for (i, header) in login.headers.iter().enumerate() {
        let here = format!("{at}.headers[{i}]");
        if let Err(message) = check_login_header(header) {
            report.error(here, message);
        } else if !seen.insert(plain_name(header)) {
            report.error(here, format!("duplicate header {header:?}"));
        }
    }
}

/// Whether a login may give this header to backends.
pub fn check_login_header(name: &str) -> Result<(), String> {
    if name.parse::<HeaderName>().is_err() {
        return Err(format!("invalid header name {name:?}"));
    }
    match RESERVED.contains(&plain_name(name).as_str()) {
        true => Err(format!(
            "{name:?} is set by 3lisx itself or belongs to the request of the client"
        )),
        false => Ok(()),
    }
}

/// The name of a header as backends could read it: many treat `_` and `-` alike, and PHP-FPM
/// also `.` and other characters.
pub fn plain_name(name: &str) -> String {
    let plain = |c: char| match c.is_ascii_alphanumeric() {
        true => c.to_ascii_lowercase(),
        false => '-',
    };
    name.chars().map(plain).collect()
}

/// Whether people can be sent there. `{url}` stands for the address they asked for.
pub fn check_login_page(target: &str) -> Result<(), String> {
    let example = target.replace("{url}", "x");
    let is_https = example.parse::<Uri>().is_ok_and(|uri| {
        uri.scheme_str() == Some("https") && uri.host().is_some_and(|host| !host.is_empty())
    });
    // The host must not depend on the visitor.
    let host = target.split('/').nth(2).unwrap_or_default();
    let is_fixed = !host.contains('{') && !example.contains(['{', '}']);
    match target.is_ascii() && is_fixed && is_https {
        true => Ok(()),
        false => Err(format!(
            "{target:?} is not an absolute https URL in ASCII characters, with {{url}} where the \
             login server expects the address to return to"
        )),
    }
}

pub(super) fn check_site_login(
    report: &mut Report,
    at: &str,
    site: &Site,
    config: &Config,
    logins: &Names,
) {
    if let Some(name) = &site.login {
        check_name(report, format!("{at}.login"), name, logins);
    }
    for (j, route) in site.routes.iter().enumerate() {
        let at = format!("{at}.route[{j}]");
        if let Some(name) = &route.login {
            check_name(report, format!("{at}.login"), name, logins);
        }
        if route.public && route.login.is_some() {
            report.error(
                format!("{at}.public"),
                "contradicts the \"login\" of the route",
            );
        } else if route.public && site.login.is_none() {
            let message = "only possible if the site has a \"login\"";
            report.error(format!("{at}.public"), message);
        }
    }
    check_spellings(report, at, site);
    let is_protected = site.routes.iter().any(|r| site.login_of(r).is_some());
    let is_unencrypted = config
        .listeners
        .iter()
        .any(|l| l.protocol == Protocol::Http && site.listeners.contains(&l.name));
    if is_protected && is_unencrypted {
        let message = "a login needs https listeners only, otherwise others can read its cookie";
        report.error(format!("{at}.listeners"), message);
    }
}

/// Requests for two such routes could not be told apart on every backend (ADR-0055).
fn check_spellings(report: &mut Report, at: &str, site: &Site) {
    let mut known = HashMap::new();
    for (j, route) in site.routes.iter().enumerate() {
        let login = site.login_of(route);
        let (other, its_login) = *known.entry(Scope::of(route).folded()).or_insert((j, login));
        if login != its_login {
            let message = format!(
                "only differs in its spelling from route[{other}], so both need the same login"
            );
            report.error(format!("{at}.route[{j}].path"), message);
        }
    }
}

fn check_name(report: &mut Report, at: String, name: &str, logins: &Names) {
    if !logins.contains_key(name) {
        report.error(at, format!("unknown login {name:?}"));
    }
}
