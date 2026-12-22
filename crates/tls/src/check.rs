mod chain;
mod key;
mod names;

use std::{
    fs,
    path::Path,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use elisx_config::{
    Certificate, Config, Problem, Protocol, Severity, TlsProfile, read_file, read_private,
};
use rustls::{RootCertStore, sign::CertifiedKey};
use zeroize::Zeroizing;

use self::chain::check_chain;
use crate::{
    LoadedCertificates,
    certificate::{acme_roots, parse_chain, with_key},
    loaded::Loaded,
};

/// Reads all certificates and checks whether they fit the sites and TLS profiles that use
/// them. Missing files are skipped because [`elisx_config::check_files`] reports them.
pub fn check_certificates(
    config: &Config,
    roots: &RootCertStore,
    now: SystemTime,
) -> (LoadedCertificates, Vec<Problem>) {
    check_some(config, |_| true, roots, now)
}

pub(crate) fn check_some(
    config: &Config,
    is_wanted: impl Fn(&Certificate) -> bool,
    roots: &RootCertStore,
    now: SystemTime,
) -> (LoadedCertificates, Vec<Problem>) {
    let now = since_epoch(now);
    let mut certificates = LoadedCertificates::default();
    let mut problems = Vec::new();
    let acme = config.acme.as_ref().map(acme_roots).transpose();
    let acme = acme.unwrap_or_else(|message| {
        problems.push(Problem {
            severity: Severity::Error,
            at: "acme.roots".into(),
            message,
        });
        Some(RootCertStore::empty())
    });
    let acme = acme.unwrap_or_else(RootCertStore::empty);
    let all = config.certificates.iter().enumerate();
    for (i, certificate) in all.filter(|(_, certificate)| is_wanted(certificate)) {
        let mut findings = Findings::default();
        let trust = match certificate.acme {
            true => Trust::Required(&acme),
            false => Trust::Expected(roots),
        };
        let loaded = load(config, certificate, trust, now, &mut findings);
        let is_usable = loaded.as_ref().is_some_and(|loaded| loaded.is_usable);
        problems.extend(findings.0.into_iter().map(|(field, finding)| {
            let (severity, message) = match certificate.acme {
                true => as_warning(finding, is_usable),
                false => finding,
            };
            Problem {
                severity,
                at: format!("certificate[{i}].{field}"),
                message,
            }
        }));
        if let Some(loaded) = loaded {
            certificates.insert(&certificate.name, loaded);
        }
    }
    (certificates, problems)
}

/// Who may have signed a certificate.
#[derive(Clone, Copy)]
pub enum Trust<'a> {
    /// One of these roots, and the names are exactly the hosts. For certificates that 3lisx
    /// obtains itself.
    Required(&'a RootCertStore),
    /// Anybody, with a warning if it is none of these roots.
    Expected(&'a RootCertStore),
    /// Anybody, such as the certificate of the management, whose fingerprint people compare.
    Anybody,
}

/// Whether a certificate can be used for all of this. Gives the first reason against it.
pub fn check_certificate(
    certificate: &CertifiedKey,
    uses: &Uses,
    trust: Trust<'_>,
    now: SystemTime,
) -> Result<(), String> {
    let found = check_chain(&certificate.cert, uses, trust, since_epoch(now));
    let mut all = found.names.into_iter().chain(found.chain);
    match all.find(|(severity, _)| *severity == Severity::Error) {
        Some((_, message)) => Err(message),
        None => Ok(()),
    }
}

/// Checks a certificate in DER that can contain anything.
#[cfg(fuzzing)]
pub fn check_fuzzed(certificate: &[u8]) {
    let uses = Uses {
        hosts: vec!["a.example".into(), "*.a.example".into()],
        listeners: vec![("https".into(), TlsProfile::Strict)],
    };
    let now = since_epoch(SystemTime::now());
    let roots = RootCertStore::empty();
    let _ = check_chain(&[certificate.into()], &uses, Trust::Required(&roots), now);
}

/// Every file is read once, so that what was checked is what is used.
fn load(
    config: &Config,
    certificate: &Certificate,
    trust: Trust<'_>,
    now: Duration,
    findings: &mut Findings,
) -> Option<Loaded> {
    let files = config.files_of(certificate)?;
    let chain_kind = match files.key == files.chain {
        true => Kind::of_key(certificate),
        false => Kind::Public,
    };
    let chain_pem = findings.unless_error("chain", read(&files.chain, chain_kind)?)?;
    let chain = parse_chain(&chain_pem).map_err(|e| format!("{:?}: {e}", files.chain));
    let chain = findings.unless_error("chain", chain)?;

    let found = check_chain(&chain, &Uses::of(config, certificate), trust, now);
    let is_usable = !found.chain.iter().any(|f| f.0 == Severity::Error);
    for finding in found.chain.into_iter().chain(found.names) {
        findings.0.push(("chain", finding));
    }

    let key_pem = match files.key == files.chain {
        true => chain_pem,
        false => findings.unless_error("key", read(&files.key, Kind::of_key(certificate))?)?,
    };
    let certificate = with_key(chain, &key_pem).map_err(|e| format!("{:?}: {e}", files.key));
    Some(Loaded {
        certificate: Arc::new(findings.unless_error("key", certificate)?),
        is_usable,
    })
}

/// What a file contains, which decides who may have access.
#[derive(Clone, Copy)]
enum Kind {
    Public,
    /// A key that a person keeps. Its group may read it, as the group `ssl-cert` of Debian.
    Key,
    /// Written by 3lisx, only for itself.
    Stored,
}

impl Kind {
    fn of_key(certificate: &Certificate) -> Self {
        match certificate.acme {
            true => Self::Stored,
            false => Self::Key,
        }
    }
}

/// `None` if there is no such file.
fn read(path: &str, kind: Kind) -> Option<Result<Zeroizing<Vec<u8>>, String>> {
    let file = Path::new(path);
    let content = fs::symlink_metadata(file).is_ok().then(|| match kind {
        Kind::Public => read_file(file, 0),
        Kind::Key => read_file(file, 0o027),
        Kind::Stored => read_private(file),
    })?;
    Some(content.map_err(|e| format!("cannot read {path:?}: {e}")))
}

/// An automatic certificate can be replaced without a person.
fn as_warning((severity, message): Finding, is_usable: bool) -> Finding {
    let consequence = match is_usable {
        true => "a new certificate will be requested",
        false => "HTTPS is refused for its hosts until a new certificate has been obtained",
    };
    match severity {
        Severity::Error => warning(format!("{message}; {consequence}")),
        Severity::Warning => (severity, message),
    }
}

fn since_epoch(time: SystemTime) -> Duration {
    time.duration_since(UNIX_EPOCH).unwrap_or_default()
}

type Finding = (Severity, String);

/// With the field of the configuration that each one belongs to.
#[derive(Default)]
struct Findings(Vec<(&'static str, Finding)>);

impl Findings {
    fn unless_error<T>(&mut self, field: &'static str, result: Result<T, String>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(message) => {
                self.0.push((field, error(message)));
                None
            }
        }
    }
}

fn error(message: impl Into<String>) -> Finding {
    (Severity::Error, message.into())
}

fn warning(message: impl Into<String>) -> Finding {
    (Severity::Warning, message.into())
}

/// Host names and HTTPS listeners (name, profile) a certificate has to serve.
#[derive(Debug, Clone, PartialEq)]
pub struct Uses {
    pub hosts: Vec<String>,
    pub listeners: Vec<(String, TlsProfile)>,
}

impl Uses {
    pub fn of(config: &Config, certificate: &Certificate) -> Self {
        let is_used_by = |listener: &str| {
            let mut sites = config.sites_of(certificate);
            sites.any(|site| site.listeners.iter().any(|name| name == listener))
        };
        let https = config
            .listeners
            .iter()
            .filter(|l| l.protocol == Protocol::Https && is_used_by(&l.name));
        Self {
            hosts: config.hosts_of(certificate).map(str::to_owned).collect(),
            listeners: https
                .map(|l| (l.name.clone(), l.tls_profile.unwrap_or(TlsProfile::Modern)))
                .collect(),
        }
    }
}
