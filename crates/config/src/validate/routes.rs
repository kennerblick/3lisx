use std::collections::HashSet;

use http::Uri;

use super::{Names, check_absolute};
use crate::{Route, problem::Report};

pub(super) fn check_routes(report: &mut Report, at: &str, routes: &[Route], upstreams: &Names) {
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
        if route.upstream.is_some() && route.path.contains(';') {
            let message = "requests with ';' in the path are not forwarded (ADR-0036)";
            report.error(format!("{at}.path"), message);
        }
        if let Some(root) = &route.root {
            check_absolute(report, format!("{at}.root"), root);
            if root.trim_matches('/').is_empty() && !root.is_empty() {
                report.warn(format!("{at}.root"), "publishes the whole file system");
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
