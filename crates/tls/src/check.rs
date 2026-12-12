mod chain;
mod key;
mod names;

use std::{
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use elisx_config::{Config, Problem, Protocol, Severity, TlsProfile};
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
            problems.push(Problem {
                severity,
                at: format!("certificate[{i}].{field}"),
                message,
            });
        };
        if !Path::new(&certificate.chain).is_file() {
            continue;
        }
        let chain = match read_chain(&certificate.chain) {
            Ok(chain) => chain,
            Err(message) => {
                report("chain", error(message));
                continue;
            }
        };
        for finding in check_chain(&chain, &uses(config, &certificate.name), roots, now) {
            report("chain", finding);
        }
        if Path::new(&certificate.key).is_file()
            && let Err(message) = with_key(chain, &certificate.key)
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

fn uses<'a>(config: &'a Config, name: &str) -> Uses<'a> {
    let sites = || {
        config
            .sites
            .iter()
            .filter(|s| s.certificate.as_deref() == Some(name))
    };
    Uses {
        hosts: sites()
            .flat_map(|s| s.hosts.iter().map(String::as_str))
            .collect(),
        listeners: config
            .listeners
            .iter()
            .filter(|l| l.protocol == Protocol::Https)
            .filter(|l| sites().any(|s| s.listeners.contains(&l.name)))
            .map(|l| (l.name.as_str(), l.tls_profile.unwrap_or(TlsProfile::Modern)))
            .collect(),
    }
}
