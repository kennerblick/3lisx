use std::{
    collections::HashSet,
    path::{Component, Path},
};

use crate::{Config, HostMap, Log, LogFormat, problem::Report};

pub fn check_logs(report: &mut Report, config: &Config) {
    let hosts = || config.sites.iter().flat_map(|site| &site.hosts);
    let served: HostMap<()> = hosts().map(|host| (host.clone(), ())).collect();
    let is_served = |host: &str| served.get(host).is_some() || hosts().any(|known| known == host);

    let mut targets = HashSet::new();
    for (i, log) in config.logs.iter().enumerate() {
        let at = format!("log[{i}]");
        if !targets.insert(&log.file) {
            report.error(&at, "another log already writes to the same place");
        }
        if let Some(file) = &log.file
            && let Err(message) = check_path(config, Path::new(file))
        {
            report.error(format!("{at}.file"), message);
        }
        for host in log.hosts.iter().filter(|host| !is_served(host)) {
            let message = format!("no site has the host {host:?}, so nothing would be logged");
            report.error(format!("{at}.hosts"), message);
        }
    }
    let has_requests = |log: &Log| log.format != LogFormat::Errors;
    if !config.logs.is_empty() && !config.logs.iter().any(has_requests) {
        report.warn("log", "requests are not logged, only refused ones");
    }
}

/// The ending keeps logs from being appended to certificates and other files of 3lisx.
fn check_path(config: &Config, file: &Path) -> Result<(), &'static str> {
    if !file.is_absolute() || file.components().any(|part| part == Component::ParentDir) {
        return Err("must be an absolute path without \"..\"");
    }
    if file.extension().is_none_or(|extension| extension != "log") {
        return Err("must end with .log");
    }
    let routes = config.sites.iter().flat_map(|site| &site.routes);
    let mut roots = routes.filter_map(|route| route.root.as_ref());
    if roots.any(|root| file.starts_with(root)) {
        return Err("visitors could read it, because a route delivers this directory");
    }
    Ok(())
}
