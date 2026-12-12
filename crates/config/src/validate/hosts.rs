use std::{collections::HashMap, net::IpAddr};

use super::Names;
use crate::{Config, Protocol, Site, problem::Report};

pub(super) fn check_hosts(report: &mut Report, at: &str, hosts: &[String]) {
    if hosts.is_empty() {
        report.error(format!("{at}.hosts"), "at least one host is required");
    }
    for (j, host) in hosts.iter().enumerate() {
        if let Err(message) = check_host(host) {
            report.error(format!("{at}.hosts[{j}]"), message);
        }
    }
}

pub(super) fn check_host(host: &str) -> Result<(), String> {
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

pub(super) fn check_site_listeners(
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
