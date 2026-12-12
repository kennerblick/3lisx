use std::time::{Duration, SystemTime, UNIX_EPOCH};

use elisx_config::CertificateFiles;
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

/// Reads a chain and its key and makes sure that they belong together.
pub fn load_certificate(files: &CertificateFiles) -> Result<CertifiedKey, String> {
    let chain = read_chain(&files.chain)?;
    with_key(chain, &files.key)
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

pub(crate) fn read_chain(path: &str) -> Result<Vec<CertificateDer<'static>>, String> {
    let chain = CertificateDer::pem_file_iter(path)
        .and_then(Iterator::collect::<Result<Vec<_>, _>>)
        .map_err(|e| format!("cannot read {path:?}: {e}"))?;
    if chain.is_empty() {
        return Err(format!("{path:?} contains no PEM certificate"));
    }
    Ok(chain)
}

pub(crate) fn with_key(
    chain: Vec<CertificateDer<'static>>,
    path: &str,
) -> Result<CertifiedKey, String> {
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
