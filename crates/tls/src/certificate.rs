use std::{
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use elisx_config::{Acme, read_file};

use rustls::{
    RootCertStore,
    crypto::aws_lc_rs::default_provider,
    pki_types::{CertificateDer, PrivateKeyDer, ServerName, pem::PemObject},
    sign::CertifiedKey,
};
use webpki::EndEntityCert;
use x509_parser::parse_x509_certificate;

/// The root certificates of the operating system. Unreadable entries are left
/// out, which can only lead to more warnings, never to fewer.
pub fn system_roots() -> RootCertStore {
    let mut roots = RootCertStore::empty();
    roots.add_parsable_certificates(rustls_native_certs::load_native_certs().certs);
    roots
}

/// What the certificates of an authority must lead to: the roots in its file, or the system's.
pub fn acme_roots(acme: &Acme) -> Result<RootCertStore, String> {
    let Some(path) = &acme.roots else {
        return Ok(system_roots());
    };
    // Whoever can change it decides which certificates are trusted.
    let pem = read_file(Path::new(path), 0o022).map_err(|e| format!("cannot use {path:?}: {e}"))?;
    let mut roots = RootCertStore::empty();
    let certificates = parse_chain(&pem).map_err(|e| format!("{path:?}: {e}"))?;
    let (_, ignored) = roots.add_parsable_certificates(certificates);
    if ignored > 0 {
        return Err(format!("{path:?}: {ignored} certificates cannot be roots"));
    }
    Ok(roots)
}

/// Takes a chain and its key from PEM and makes sure that they belong together.
pub fn parse_certificate(chain: &[u8], key: &[u8]) -> Result<CertifiedKey, String> {
    with_key(parse_chain(chain)?, key)
}

/// Whether clients accept the certificate for this host, apart from its issuer.
pub fn covers(certificate: &CertifiedKey, host: &str) -> bool {
    let Ok(leaf) = certificate.end_entity_cert() else {
        return false;
    };
    let (Ok(leaf), Ok(host)) = (EndEntityCert::try_from(leaf), ServerName::try_from(host)) else {
        return false;
    };
    leaf.verify_is_valid_for_subject_name(&host).is_ok()
}

/// Start and end of the validity of a certificate.
pub fn validity(certificate: &CertifiedKey) -> Option<(SystemTime, SystemTime)> {
    let leaf = certificate.end_entity_cert().ok()?;
    let (_, parsed) = parse_x509_certificate(leaf).ok()?;
    let time = |seconds| Some(UNIX_EPOCH + Duration::from_secs(u64::try_from(seconds).ok()?));
    let validity = parsed.validity();
    Some((
        time(validity.not_before.timestamp())?,
        time(validity.not_after.timestamp())?,
    ))
}

pub(crate) fn parse_chain(pem: &[u8]) -> Result<Vec<CertificateDer<'static>>, String> {
    let chain = CertificateDer::pem_slice_iter(pem)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| format!("cannot read the certificates: {e}"))?;
    if chain.is_empty() {
        return Err("contains no PEM certificate".into());
    }
    Ok(chain)
}

pub(crate) fn with_key(
    chain: Vec<CertificateDer<'static>>,
    pem: &[u8],
) -> Result<CertifiedKey, String> {
    let key = PrivateKeyDer::from_pem_slice(pem)
        .map_err(|e| format!("cannot read a private key: {e}"))?;
    let key = default_provider()
        .key_provider
        .load_private_key(key)
        .map_err(|e| format!("unsupported private key: {e}"))?;
    let certified = CertifiedKey::new(chain, key);
    certified
        .keys_match()
        .map_err(|_| "the key does not belong to the certificate")?;
    Ok(certified)
}
