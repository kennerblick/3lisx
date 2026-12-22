use std::time::Duration;

use elisx_config::Severity;
use rustls::{
    crypto::aws_lc_rs::default_provider,
    pki_types::{CertificateDer, TrustAnchor, UnixTime},
};
use webpki::{EndEntityCert, KeyUsage, anchor_from_trusted_cert};
use x509_parser::{certificate::X509Certificate, parse_x509_certificate};

use super::{
    Finding, Trust, Uses, error,
    key::check_key,
    names::{check_names, extra_names},
    warning,
};

/// Warn when less than this part of the lifetime is left. A fixed number of days
/// does not suit lifetimes between 6 days and several years.
const EXPIRY_WARNING_DIVISOR: i64 = 5;

pub(super) struct Found {
    pub chain: Vec<Finding>,
    /// Hosts that are not covered. The certificate still serves the others.
    pub names: Vec<Finding>,
}

pub(super) fn check_chain(
    chain: &[CertificateDer<'_>],
    uses: &Uses,
    trust: Trust<'_>,
    now: Duration,
) -> Found {
    let broken = |message: String| Found {
        chain: vec![error(message)],
        names: Vec::new(),
    };
    let mut parsed = Vec::new();
    for (i, der) in chain.iter().enumerate() {
        match parse_x509_certificate(der) {
            Ok((_, certificate)) => parsed.push(certificate),
            Err(e) => return broken(format!("certificate {} is invalid: {e}", i + 1)),
        }
    }
    let Some(leaf) = parsed.first() else {
        return broken("the chain is empty".into());
    };

    let mut findings = Vec::new();
    for (i, certificate) in parsed.iter().enumerate() {
        findings.extend(check_validity(i, certificate, now));
    }
    let names = check_names(leaf, &uses.hosts);
    findings.extend(check_key(leaf, &uses.listeners));
    findings.extend(check_order(&parsed));
    if let Trust::Required(_) = trust {
        findings.extend(extra_names(leaf, &uses.hosts));
    }

    // A broken or expired chain fails here too; one message for it is enough.
    if !findings.iter().any(|f| f.0 == Severity::Error) {
        let found = check_signatures(chain, trust, now);
        findings.extend(found.filter(|f| f.0 == Severity::Error || names.is_empty()));
    }
    Found {
        chain: findings,
        names,
    }
}

fn check_order(chain: &[X509Certificate]) -> Vec<Finding> {
    let mut findings = Vec::new();
    for (i, pair) in chain.windows(2).enumerate() {
        if pair[0].issuer().as_raw() != pair[1].subject().as_raw() {
            findings.push(error(format!(
                "certificate {} was not issued by certificate {}, the order must be \
                 server certificate first, then each issuer",
                i + 1,
                i + 2
            )));
        } else if !pair[1].is_ca() {
            findings.push(error(format!(
                "certificate {} is not a CA certificate",
                i + 2
            )));
        }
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

/// Verifies all signatures in the chain and looks for a trusted root.
fn check_signatures(
    chain: &[CertificateDer<'_>],
    trust: Trust<'_>,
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
    match trust {
        Trust::Required(roots) => verify(&roots.roots).err().map(|e| {
            error(format!(
                "does not lead to a root of the authority ({e}), see roots in [acme]"
            ))
        }),
        Trust::Expected(roots) => verify(&roots.roots).err().map(|_| {
            warning(
                "does not lead to a root trusted by this system: self-signed, issued by an \
                 internal CA, or intermediate certificates are missing",
            )
        }),
        Trust::Anybody => None,
    }
}
