use std::collections::HashSet;

use http::{HeaderName, Uri};

use super::{Names, servers::check_request_path};
use crate::{Config, Login, Protocol, Site, problem::Report};

/// Set by 3lisx or needed for the connection, so no login may decide about them.
const RESERVED: [&str; 23] = [
    "connection",
    "content-length",
    "cookie",
    "expect",
    "forwarded",
    "host",
    "proxy-connection",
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
        // Many backends treat `_` and `-` alike.
        let name = header.to_ascii_lowercase().replace('_', "-");
        if name.parse::<HeaderName>().is_err() {
            report.error(here, format!("invalid header name {header:?}"));
        } else if RESERVED.contains(&name.as_str()) {
            report.error(here, format!("{header:?} is set by 3lisx itself"));
        } else if !seen.insert(name) {
            report.error(here, format!("duplicate header {header:?}"));
        }
    }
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

fn check_name(report: &mut Report, at: String, name: &str, logins: &Names) {
    if !logins.contains_key(name) {
        report.error(at, format!("unknown login {name:?}"));
    }
}
