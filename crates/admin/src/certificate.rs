use std::{error::Error, path::Path};

use aws_lc_rs::digest::{SHA256, digest};
use elisx_config::{CertificateFiles, is_private, replace_file};
use elisx_tls::{CertifiedKey, load_certificate};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair};
use time::{Duration, OffsetDateTime};

const VALIDITY: Duration = Duration::days(3650);

/// Loads the certificate of the management address. Without one, creates one that
/// nobody has signed: people compare its fingerprint.
pub fn load_or_create(directory: &Path) -> Result<CertifiedKey, String> {
    let chain = directory.join("certificate.pem");
    let key = directory.join("key.pem");
    if !chain.exists() && !key.exists() {
        create(&chain, &key).map_err(|e| format!("cannot create a certificate: {e}"))?;
    }
    if !is_private(&key).map_err(|e| format!("cannot access {key:?}: {e}"))? {
        return Err(format!("{key:?} is accessible to other users"));
    }
    load_certificate(&CertificateFiles {
        chain: chain.to_string_lossy().into(),
        key: key.to_string_lossy().into(),
    })
}

fn create(chain: &Path, key: &Path) -> Result<(), Box<dyn Error>> {
    let mut params = CertificateParams::new(["localhost", "127.0.0.1", "::1"].map(String::from))?;
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, "3lisx management");
    params.not_before = OffsetDateTime::now_utc() - Duration::DAY;
    params.not_after = OffsetDateTime::now_utc() + VALIDITY;
    let pair = KeyPair::generate()?;
    let certificate = params.self_signed(&pair)?;
    replace_file(key, pair.serialize_pem().as_bytes(), 0o600)?;
    replace_file(chain, certificate.pem().as_bytes(), 0o644)?;
    Ok(())
}

/// The SHA-256 hash of a certificate, as browsers and OpenSSL show it.
pub fn fingerprint(certificate: &CertifiedKey) -> String {
    let leaf = certificate.cert.first().map_or(&[][..], |leaf| leaf);
    let hash = digest(&SHA256, leaf);
    let bytes = hash.as_ref().iter().map(|byte| format!("{byte:02X}"));
    bytes.collect::<Vec<_>>().join(":")
}
