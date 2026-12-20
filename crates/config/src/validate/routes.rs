use std::{collections::HashSet, ops::RangeInclusive};

use http::Uri;

use super::{Names, check_absolute, check_request_limit};
use crate::{MOST_COMPARISONS, Route, Scope, find_route, is_program, problem::Report};

/// From the limit that holds without an entry to one day.
const IDLE_SECONDS: RangeInclusive<u64> = 75..=86_400;

pub(super) fn check_routes(report: &mut Report, at: &str, routes: &[Route], upstreams: &Names) {
    if routes.is_empty() {
        report.error(format!("{at}.route"), "at least one route is required");
    }
    let mut scopes = HashSet::new();
    for (j, route) in routes.iter().enumerate() {
        let at = format!("{at}.route[{j}]");
        if let Err(message) = check_path(&route.path) {
            report.error(format!("{at}.path"), message);
        }
        check_scope(report, &at, route);
        if let Some(limit) = &route.limit {
            check_request_limit(report, &at, limit);
        }
        check_idle(report, format!("{at}.idle_seconds"), route);
        // "/a" and "/a/" match the same requests.
        if !scopes.insert(Scope::of(route)) {
            report.error(
                format!("{at}.path"),
                format!("duplicate path {:?}", route.title()),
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
        if route.upstream.is_some() && route.path.contains(';') {
            let message = "requests with ';' in the path are not forwarded (ADR-0036)";
            report.error(format!("{at}.path"), message);
        }
        if let Some(root) = &route.root {
            check_absolute(report, format!("{at}.root"), root);
            if root.trim_matches('/').is_empty() && !root.is_empty() {
                report.warn(format!("{at}.root"), "publishes the whole file system");
            }
            let last = route.path.rsplit('/').next().unwrap_or_default();
            if is_program(last, &[]) || route.ending.as_deref().is_some_and(|e| is_program(e, &[]))
            {
                let message = "always gives status 404, 3lisx never delivers PHP files as text";
                report.warn(format!("{at}.root"), message);
            }
        }
        if let Some(target) = &route.redirect
            && !is_redirect_target(target)
        {
            report.error(
                format!("{at}.redirect"),
                format!("{target:?} is not an absolute http(s) URL in ASCII characters"),
            );
        }
    }
    warn_about_hidden_endings(report, at, routes);
}

fn check_idle(report: &mut Report, at: String, route: &Route) {
    let Some(seconds) = route.idle_seconds else {
        return;
    };
    if route.upstream.is_none() {
        report.error(&at, "only possible with \"upstream\"");
    }
    if !IDLE_SECONDS.contains(&seconds) {
        let (least, most) = (IDLE_SECONDS.start(), IDLE_SECONDS.end());
        report.error(&at, format!("must be between {least} and {most}"));
    }
}

fn check_scope(report: &mut Report, at: &str, route: &Route) {
    let Some(ending) = &route.ending else { return };
    if route.exact {
        let message = "\"exact\" and \"ending\" contradict each other";
        report.error(format!("{at}.ending"), message);
    }
    let letters = ending.strip_prefix('.').unwrap_or_default();
    let is_usual = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    if letters.is_empty() || !letters.bytes().all(is_usual) {
        let message = format!("invalid ending {ending:?}: must be a dot and a-z or 0-9");
        report.error(format!("{at}.ending"), message);
    }
}

/// A route with a longer path also answers for the ending, which is easily overlooked.
fn warn_about_hidden_endings(report: &mut Report, at: &str, routes: &[Route]) {
    let scopes: Vec<Scope> = routes.iter().map(Scope::of).collect();
    let endings = routes.iter().filter(|route| route.ending.is_some()).count();
    let comparisons = endings.saturating_mul(routes.len() - endings);
    if comparisons.saturating_mul(routes.len()) > MOST_COMPARISONS {
        let message = "too many to find those that an \"ending\" does not reach";
        report.warn(format!("{at}.route"), message);
        return;
    }
    for (j, route) in routes.iter().enumerate() {
        let Some(ending) = &route.ending else {
            continue;
        };
        let start = format!("{}/", route.path.trim_end_matches('/'));
        let hides = |other: &&Route| {
            let path = other.path.trim_end_matches('/');
            let is_below = format!("{path}/").starts_with(&start);
            let program = format!("{path}/x{ending}");
            let answers = || find_route(&scopes, |scope| scope, program.as_bytes());
            is_below && answers() == Some(&Scope::of(other))
        };
        let others = routes.iter().filter(|other| other.ending.is_none());
        let hiding: Vec<&str> = others
            .filter(hides)
            .map(|other| other.path.as_str())
            .collect();
        if !hiding.is_empty() {
            let message = format!(
                "not for paths below {}, because their routes are longer",
                hiding.join(", ")
            );
            report.warn(format!("{at}.route[{j}].ending"), message);
        }
    }
}

fn is_redirect_target(target: &str) -> bool {
    let example = target
        .replace("{host}", "example.com")
        .replace("{uri}", "/");
    // Uri rejects control characters, so no header injection. Other characters
    // than ASCII cannot be sent in a header.
    target.is_ascii()
        && !example.contains(['{', '}'])
        && example.parse::<Uri>().is_ok_and(|uri| {
            matches!(uri.scheme_str(), Some("http" | "https"))
                && uri.host().is_some_and(|host| !host.is_empty())
        })
}

/// Only paths that are already in normal form, so that a route can never
/// differ from the normalised request path it is compared with.
pub fn check_path(path: &str) -> Result<(), String> {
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
