use super::check_absolute;
use crate::{Config, Route, Site, is_program, problem::Report};

/// Checks what a route needs for FastCGI, and start pages, which can be programs.
pub(super) fn check_scripts(report: &mut Report, at: &str, site: &Site, config: &Config) {
    for (j, route) in site.routes.iter().enumerate() {
        let at = format!("{at}.route[{j}]");
        check_script_root(report, &at, route, speaks_fastcgi(route, config));
        warn_about_source_code(report, &at, route, config);
        if let Some(index) = &route.index {
            if route.root.is_none() {
                report.error(format!("{at}.index"), "only possible with \"root\"");
            }
            check_index(report, &at, site, route, index);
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

/// A single script is no reason to expect anything about other files.
fn warn_about_source_code(report: &mut Report, at: &str, route: &Route, config: &Config) {
    let mut sites = config.sites.iter();
    if !route.exact || !sites.any(|site| site.shares_files_with(route)) {
        return;
    }
    match route.script_ending() {
        Some(ending) if is_program(&format!("x{ending}"), &[]) => {}
        Some(ending) => {
            let message = format!(
                "routes with \"root\" for the same directory do not deliver any {ending} files, \
                 because they could be scripts as well"
            );
            report.warn(at, message);
        }
        None => {
            let message = "the script has no ending, so other routes or sites with \"root\" for the \
                           same directory could show its source code";
            report.warn(at, message);
        }
    }
}

fn check_index(report: &mut Report, at: &str, site: &Site, route: &Route, index: &[String]) {
    if index.is_empty() {
        report.error(format!("{at}.index"), "at least one name is required");
    }
    for (i, name) in index.iter().enumerate() {
        if let Err(message) = check_start_page(site, route, name) {
            report.error(format!("{at}.index[{i}]"), message);
        }
        if index[..i].contains(name) {
            report.error(format!("{at}.index[{i}]"), "duplicate name");
        }
    }
}

/// Whether the route can deliver this file for a directory. A program needs a route that runs
/// it, with the same login, because visitors reach it through the path of the directory.
pub fn check_start_page(site: &Site, route: &Route, name: &str) -> Result<(), String> {
    let is_usual = |b: u8| b.is_ascii_alphanumeric() || b"-_.".contains(&b);
    if name.is_empty() || name.starts_with('.') || !name.bytes().all(is_usual) {
        return Err(format!(
            "invalid name {name:?}, use letters, digits, '-', '_' and '.'"
        ));
    }
    if !is_program(name, &site.program_endings()) {
        return Ok(());
    }
    let scripts = site.routes.iter().filter(|r| r.script_root.is_some());
    let mut runs = scripts
        .filter(|other| is_below(route, other) && can_run(other, name))
        .peekable();
    if runs.peek().is_none() {
        return Err(format!(
            "no route with \"script_root\" below this path runs {name:?}"
        ));
    }
    match runs.find(|other| site.login_of(other) != site.login_of(route)) {
        Some(other) => Err(format!(
            "the route {:?} needs the same login",
            other.title()
        )),
        None => Ok(()),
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
