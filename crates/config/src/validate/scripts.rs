use super::check_absolute;
use crate::{Config, Route, Site, is_program, problem::Report};

/// Checks what a route needs for FastCGI, and start pages, which can be programs.
pub(super) fn check_scripts(report: &mut Report, at: &str, site: &Site, config: &Config) {
    for (j, route) in site.routes.iter().enumerate() {
        let at = format!("{at}.route[{j}]");
        check_script_root(report, &at, route, speaks_fastcgi(route, config));
        if let Some(index) = &route.index {
            if route.root.is_none() {
                report.error(format!("{at}.index"), "only possible with \"root\"");
            }
            check_index(report, &at, index);
            check_programs(report, &at, site, route, index);
        }
    }
}

fn speaks_fastcgi(route: &Route, config: &Config) -> bool {
    let mut upstreams = config.upstreams.iter();
    upstreams.any(|u| Some(&u.name) == route.upstream.as_ref() && u.speaks_fastcgi())
}

fn check_script_root(report: &mut Report, at: &str, route: &Route, speaks_fastcgi: bool) {
    let here = format!("{at}.script_root");
    match &route.script_root {
        None if speaks_fastcgi => {
            report.error(here, "required, because the upstream speaks FastCGI");
        }
        Some(_) if !speaks_fastcgi => {
            report.error(here, "only possible with an upstream that speaks FastCGI");
        }
        Some(root) if root.trim_matches('/').is_empty() => {
            report.error(here, "must not be the whole file system");
        }
        Some(root) => check_absolute(report, here, root),
        None => {}
    }
    if speaks_fastcgi {
        if !route.exact && route.ending.is_none() {
            let message = "FastCGI needs \"exact\" or \"ending\", so that it only gets scripts";
            report.error(at, message);
        }
        if route.exact && route.path.ends_with('/') {
            report.error(format!("{at}.path"), "must name a script");
        }
    }
}

fn check_index(report: &mut Report, at: &str, index: &[String]) {
    if index.is_empty() {
        report.error(format!("{at}.index"), "at least one name is required");
    }
    for (i, name) in index.iter().enumerate() {
        let is_usual = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
        if name.is_empty() || name.starts_with('.') || !name.bytes().all(is_usual) {
            let message = format!("invalid name {name:?}, use letters, digits, '-', '_' and '.'");
            report.error(format!("{at}.index[{i}]"), message);
        }
        if index[..i].contains(name) {
            report.error(format!("{at}.index[{i}]"), "duplicate name");
        }
    }
}

/// A start page that is a program needs a route that runs it, with the same login, because
/// visitors reach it through the path of the directory.
fn check_programs(report: &mut Report, at: &str, site: &Site, route: &Route, index: &[String]) {
    let endings = site.program_endings();
    let programs = index.iter().enumerate();
    for (i, name) in programs.filter(|(_, name)| is_program(name, &endings)) {
        let mut runs = site
            .routes
            .iter()
            .filter(|other| other.script_root.is_some() && is_below(route, other))
            .filter(|other| can_run(other, name))
            .peekable();
        let here = format!("{at}.index[{i}]");
        if runs.peek().is_none() {
            let message = format!("no route with \"script_root\" below this path runs {name:?}");
            report.error(here, message);
        } else if let Some(other) = runs.find(|r| site.login_of(r) != site.login_of(route)) {
            let message = format!("the route {:?} needs the same login", other.title());
            report.error(here, message);
        }
    }
}

fn is_below(route: &Route, other: &Route) -> bool {
    let start = format!("{}/", route.path.trim_end_matches('/'));
    format!("{}/", other.path.trim_end_matches('/')).starts_with(&start)
}

fn can_run(route: &Route, name: &str) -> bool {
    match &route.ending {
        Some(ending) => name.to_ascii_lowercase().ends_with(ending),
        None => route.path.rsplit('/').next() == Some(name),
    }
}
