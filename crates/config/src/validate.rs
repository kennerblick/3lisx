mod health;
mod hosts;
mod listeners;
mod routes;
mod servers;
#[cfg(test)]
mod tests;

use std::collections::HashMap;

use self::{
    health::check_health,
    hosts::{check_hosts, check_site_listeners},
    listeners::check_listeners,
    routes::check_routes,
    servers::check_servers,
};
use crate::{Config, Problem, SCHEMA_VERSION, problem::Report};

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
    if let Some(health) = &config.health {
        check_health(&mut report, health, &config.listeners);
    }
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

fn check_absolute(report: &mut Report, at: String, path: &str) {
    // Not Path::is_absolute: 3lisx targets Linux, but a configuration must
    // validate the same way on every developer machine.
    if !path.starts_with('/') || path.contains('\0') {
        report.error(at, format!("{path:?} is not an absolute path"));
    }
}
