use elisx_config::Certificate;
use rustls::{
    RootCertStore,
    crypto::aws_lc_rs::default_provider,
    pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject},
    sign::CertifiedKey,
};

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
