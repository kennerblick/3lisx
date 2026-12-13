mod chain;
mod key;
mod names;

use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use elisx_config::{Certificate, Config, Problem, Protocol, Severity, TlsProfile};
use rustls::RootCertStore;

use self::chain::check_chain;
use crate::certificate::{read_chain, with_key};

/// Checks the contents of all certificates and whether they fit the sites and
/// TLS profiles that use them. Missing files are skipped because
/// [`elisx_config::check_files`] reports them.
pub fn check_certificates(config: &Config, roots: &RootCertStore, now: SystemTime) -> Vec<Problem> {
    let now = now.duration_since(UNIX_EPOCH).unwrap_or_default();
    let mut problems = Vec::new();
    for (i, certificate) in config.certificates.iter().enumerate() {
        let mut report = |field: &str, (severity, message): Finding| {
            let (severity, message) = if certificate.acme && severity == Severity::Error {
                let consequence = "a new certificate will be requested";
                (Severity::Warning, format!("{message}; {consequence}"))
            } else {
                (severity, message)
            };
            problems.push(Problem {
                severity,
                at: format!("certificate[{i}].{field}"),
                message,
            });
        };
        let Some(files) = config.files_of(certificate) else {
            continue;
        };
        if !Path::new(&files.chain).is_file() {
            continue;
        }
        let chain = match read_chain(&files.chain) {
            Ok(chain) => chain,
            Err(message) => {
                report("chain", error(message));
                continue;
            }
        };
        for finding in check_chain(&chain, &uses(config, certificate), roots, now) {
            report("chain", finding);
        }
        if Path::new(&files.key).is_file()
            && let Err(message) = with_key(chain, &files.key)
        {
            report("key", error(message));
        }
    }
    problems
}

type Finding = (Severity, String);

fn error(message: impl Into<String>) -> Finding {
    (Severity::Error, message.into())
}

fn warning(message: impl Into<String>) -> Finding {
    (Severity::Warning, message.into())
}

/// Host names and HTTPS listeners (name, profile) a certificate has to serve.
struct Uses<'a> {
    hosts: Vec<&'a str>,
    listeners: Vec<(&'a str, TlsProfile)>,
}

fn uses<'a>(config: &'a Config, certificate: &'a Certificate) -> Uses<'a> {
    Uses {
        hosts: config.hosts_of(certificate).collect(),
        listeners: config
            .listeners
            .iter()
            .filter(|l| l.protocol == Protocol::Https)
            .filter(|l| {
                let mut sites = config.sites_of(certificate);
                sites.any(|s| s.listeners.contains(&l.name))
            })
            .map(|l| (l.name.as_str(), l.tls_profile.unwrap_or(TlsProfile::Modern)))
            .collect(),
    }
}
