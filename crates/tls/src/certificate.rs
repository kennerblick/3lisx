use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use elisx_config::{Certificate, Config, Problem, Protocol, Severity, TlsProfile};
use rustls::{
    RootCertStore,
    crypto::aws_lc_rs::default_provider,
    pki_types::{CertificateDer, PrivateKeyDer, TrustAnchor, UnixTime, pem::PemObject},
    sign::CertifiedKey,
};
use webpki::{EndEntityCert, KeyUsage, anchor_from_trusted_cert};
use x509_parser::{
    certificate::X509Certificate, extensions::GeneralName, parse_x509_certificate,
    public_key::PublicKey,
};

/// Warn when less than this part of the lifetime is left. A fixed number of days
/// does not suit lifetimes between 6 days and several years.
const EXPIRY_WARNING_DIVISOR: i64 = 5;

/// The root certificates of the operating system. Unreadable entries are left
/// out, which can only lead to more warnings, never to fewer.
pub fn system_roots() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    roots
}

/// Reads a chain and its key and makes sure that they belong together.
pub fn load_certificate(certificate: &Certificate) -> Result<CertifiedKey, String> {
    let chain = read_chain(&certificate.chain)?;
    with_key(chain, &certificate.key)
}

fn read_chain(path: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let chain = CertificateDer::pem_file_iter(path)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|e| format!("cannot read {path:?}: {e}"))?;
    if chain.is_empty() {
        return Err(format!("{path:?} contains no PEM certificate"));
    }
    Ok(chain)
}

fn with_key(chain: Vec<CertificateDer<'static>>, path: &str) -> Result<CertifiedKey, String> {
    let key = PrivateKeyDer::from_pem_file(path)
        .map_err(|e| format!("cannot read a private key from {path:?}: {e}"))?;
    let key = default_provider()
        .key_provider
        .load_private_key(key)
        .map_err(|e| format!("unsupported private key in {path:?}: {e}"))?;
    let certified = CertifiedKey::new(chain, key);
    certified
        .keys_match()
        .map_err(|_| format!("{path:?} does not belong to the certificate"))?;
    Ok(certified)
}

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

fn check_chain(
    chain: &[CertificateDer<'_>],
    uses: &Uses,
    roots: &RootCertStore,
    now: Duration,
) -> Vec<Finding> {
    let mut parsed = Vec::new();
    for (i, der) in chain.iter().enumerate() {
        match parse_x509_certificate(der) {
            Ok((_, certificate)) => parsed.push(certificate),
            Err(e) => return vec![error(format!("certificate {} is invalid: {e}", i + 1))],
        }
    }
    let Some(leaf) = parsed.first() else {
        return vec![error("the chain is empty")];
    };

    let mut findings = Vec::new();
    for (i, certificate) in parsed.iter().enumerate() {
        findings.extend(check_validity(i, certificate, now));
    }
    findings.extend(check_names(leaf, &uses.hosts));
    let key = KeyKind::of(leaf);
    for (listener, profile) in &uses.listeners {
        if !key.allowed_by(*profile) {
            findings.push(error(format!(
                "{key} key is not allowed by TLS profile {:?} of listener {listener:?}",
                profile_name(*profile)
            )));
        }
    }
    if matches!(key, KeyKind::MlDsa(_)) {
        findings.push(warning(
            "most clients, including browsers, do not accept ML-DSA certificates yet",
        ));
    }

    let mut order_ok = true;
    for (i, pair) in parsed.windows(2).enumerate() {
        if pair[0].issuer().as_raw() != pair[1].subject().as_raw() {
            order_ok = false;
            findings.push(error(format!(
                "certificate {} was not issued by certificate {}, the order must be \
                 server certificate first, then each issuer",
                i + 1,
                i + 2
            )));
        } else if !pair[1].is_ca() {
            order_ok = false;
            findings.push(error(format!(
                "certificate {} is not a CA certificate",
                i + 2
            )));
        }
    }
    // A broken or expired chain fails here too; one message for it is enough.
    if order_ok && !findings.iter().any(|f| f.0 == Severity::Error) {
        findings.extend(check_signatures(chain, roots, now));
    }
    findings
}

fn check_validity(index: usize, certificate: &X509Certificate, now: Duration) -> Option<Finding> {
    let now = i64::try_from(now.as_secs()).unwrap_or(i64::MAX);
    let validity = certificate.validity();
    let (start, end) = (
        validity.not_before.timestamp(),
        validity.not_after.timestamp(),
    );
    let number = index + 1;
    if now < start {
        Some(error(format!(
            "certificate {number} is not valid before {}",
            validity.not_before
        )))
    } else if now > end {
        Some(error(format!(
            "certificate {number} expired on {}",
            validity.not_after
        )))
    } else if index == 0 && end - now < (end - start) / EXPIRY_WARNING_DIVISOR {
        Some(warning(format!(
            "the certificate expires soon, on {}",
            validity.not_after
        )))
    } else {
        None
    }
}

fn check_names(leaf: &X509Certificate, hosts: &[&str]) -> Vec<Finding> {
    // The common name is ignored, as in browsers.
    let names: Vec<&str> = match leaf.subject_alternative_name() {
        Ok(Some(extension)) => extension
            .value
            .general_names
            .iter()
            .filter_map(|name| match name {
                GeneralName::DNSName(name) => Some(*name),
                _ => None,
            })
            .collect(),
        Ok(None) => Vec::new(),
        Err(e) => return vec![error(format!("invalid subject alternative name: {e}"))],
    };
    hosts
        .iter()
        .filter(|host| !names.iter().any(|name| covers(name, host)))
        .map(|host| {
            error(format!(
                "does not cover host {host:?}, only {}",
                if names.is_empty() {
                    "no host names at all".into()
                } else {
                    names.join(", ")
                }
            ))
        })
        .collect()
}

/// A wildcard stands for exactly one label. A wildcard host therefore needs the
/// same wildcard in the certificate.
fn covers(name: &str, host: &str) -> bool {
    if name.eq_ignore_ascii_case(host) {
        return true;
    }
    match (name.strip_prefix("*."), host.split_once('.')) {
        (Some(suffix), Some((label, parent))) => {
            label != "*" && suffix.eq_ignore_ascii_case(parent)
        }
        _ => false,
    }
}

/// Verifies all signatures in the chain and looks for a trusted root.
fn check_signatures(
    chain: &[CertificateDer<'_>],
    roots: &RootCertStore,
    now: Duration,
) -> Option<Finding> {
    let verify = |anchors: &[TrustAnchor<'_>]| -> Result<(), webpki::Error> {
        EndEntityCert::try_from(&chain[0])?
            .verify_for_usage(
                default_provider().signature_verification_algorithms.all,
                anchors,
                &chain[1..],
                UnixTime::since_unix_epoch(now),
                KeyUsage::server_auth(),
                None,
                None,
            )
            .map(|_| ())
    };
    if chain.len() > 1
        && let Err(e) =
            anchor_from_trusted_cert(&chain[chain.len() - 1]).and_then(|last| verify(&[last]))
    {
        return Some(error(format!("the chain is not valid: {e}")));
    }
    verify(&roots.roots).err().map(|_| {
        warning(
            "does not lead to a root trusted by this system: self-signed, issued by an \
             internal CA, or intermediate certificates are missing",
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyKind {
    Rsa(usize),
    P256,
    P384,
    /// Parameter set 44, 65 or 87.
    MlDsa(u8),
    Other,
}

impl KeyKind {
    fn of(certificate: &X509Certificate) -> Self {
        let key = certificate.public_key();
        match key.algorithm.algorithm.to_id_string().as_str() {
            "1.2.840.113549.1.1.1" => match key.parsed() {
                Ok(PublicKey::RSA(rsa)) => Self::Rsa(rsa.key_size()),
                _ => Self::Other,
            },
            "1.2.840.10045.2.1" => {
                let curve = key
                    .algorithm
                    .parameters
                    .as_ref()
                    .and_then(|p| p.as_oid().ok());
                match curve.map(|c| c.to_id_string()).as_deref() {
                    Some("1.2.840.10045.3.1.7") => Self::P256,
                    Some("1.3.132.0.34") => Self::P384,
                    _ => Self::Other,
                }
            }
            "2.16.840.1.101.3.4.3.17" => Self::MlDsa(44),
            "2.16.840.1.101.3.4.3.18" => Self::MlDsa(65),
            "2.16.840.1.101.3.4.3.19" => Self::MlDsa(87),
            _ => Self::Other,
        }
    }

    fn allowed_by(self, profile: TlsProfile) -> bool {
        match self {
            Self::P384 | Self::MlDsa(65 | 87) => true,
            Self::P256 => profile != TlsProfile::Strict,
            Self::Rsa(bits) => match profile {
                TlsProfile::Strict => false,
                TlsProfile::Modern => bits >= 3072,
                TlsProfile::Compatibility => bits >= 2048,
            },
            Self::MlDsa(_) | Self::Other => false,
        }
    }
}

impl std::fmt::Display for KeyKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rsa(bits) => write!(f, "RSA {bits}-bit"),
            Self::P256 => f.write_str("ECDSA P-256"),
            Self::P384 => f.write_str("ECDSA P-384"),
            Self::MlDsa(set) => write!(f, "ML-DSA-{set}"),
            Self::Other => f.write_str("this type of"),
        }
    }
}

fn profile_name(profile: TlsProfile) -> &'static str {
    match profile {
        TlsProfile::Strict => "strict",
        TlsProfile::Modern => "modern",
        TlsProfile::Compatibility => "compatibility",
    }
}
