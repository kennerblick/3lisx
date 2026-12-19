use http::Uri;

use super::{check_absolute, hosts::check_host};
use crate::{Acme, Certificate, Config, Protocol, problem::Report};

const CHALLENGE_PORT: u16 = 80;

pub(super) fn check_certificates(report: &mut Report, config: &Config) {
    if let Some(acme) = &config.acme {
        check_acme(report, acme);
    }
    for (i, certificate) in config.certificates.iter().enumerate() {
        let at = format!("certificate[{i}]");
        match (certificate.acme, &certificate.chain, &certificate.key) {
            (true, None, None) => check_automatic(report, &at, certificate, config),
            (false, Some(chain), Some(key)) => {
                check_absolute(report, format!("{at}.chain"), chain);
                check_absolute(report, format!("{at}.key"), key);
            }
            _ => report.error(at, "needs either \"chain\" and \"key\" or \"acme = true\""),
        }
    }
}

fn check_acme(report: &mut Report, acme: &Acme) {
    if !acme.terms_of_service_agreed {
        report.error(
            "acme.terms_of_service_agreed",
            "must be true: read the terms of the certificate authority and agree to them",
        );
    }
    if !is_directory_url(&acme.directory) {
        report.error("acme.directory", "must be an https:// URL with a host name");
    }
    check_absolute(report, "acme.storage".into(), &acme.storage);
}

fn is_directory_url(url: &str) -> bool {
    url.is_ascii()
        && url.starts_with("https://")
        && !url.contains('@')
        && url.parse::<Uri>().is_ok_and(|uri| {
            uri.host()
                .is_some_and(|host| check_host(host).is_ok() && !host.starts_with('*'))
        })
}

fn check_automatic(report: &mut Report, at: &str, certificate: &Certificate, config: &Config) {
    let at = format!("{at}.acme");
    if config.acme.is_none() {
        report.error(&at, "needs an [acme] section");
    }
    if let Some(host) = config
        .hosts_of(certificate)
        .find(|host| host.starts_with("*."))
    {
        report.error(
            &at,
            format!("{host:?} needs a certificate from files, wildcards cannot be automatic"),
        );
    }
    let reachable = config.listeners.iter().any(|l| {
        l.protocol == Protocol::Http
            && l.address.port() == CHALLENGE_PORT
            && !l.address.ip().is_loopback()
    });
    if !reachable {
        report.warn(
            at,
            "there is no http listener on port 80 of a public address, where the certificate \
             authority checks the domain; this only works if the port is forwarded",
        );
    }
}
