use std::{error::Error, fs, path::Path, time::SystemTime};

use aws_lc_rs::digest::{SHA256, digest};
use elisx_config::TlsProfile;
use elisx_config::{create_file, read_private};
use elisx_tls::{CertifiedKey, Trust, Uses, check_certificate, parse_certificate};
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_ECDSA_P256_SHA256};
use time::{Duration, OffsetDateTime};
use zeroize::Zeroizing;

const VALIDITY: Duration = Duration::days(3650);

/// Loads the certificate of the management address. Without one, creates one that
/// nobody has signed: people compare its fingerprint. One that has expired or does not suit the
/// management is refused, because a new one would make the fingerprint that people know useless.
pub fn load_or_create(directory: &Path) -> Result<CertifiedKey, String> {
    let chain = directory.join("certificate.pem");
    let key = directory.join("key.pem");
    if !chain.exists() {
        create(&chain, &key).map_err(|e| format!("cannot create a certificate: {e}"))?;
    }
    let key_pem = read_private(&key).map_err(|e| format!("cannot use {key:?}: {e}"))?;
    let chain_pem = fs::read(&chain).map_err(|e| format!("cannot read {chain:?}: {e}"))?;
    let certificate = parse_certificate(&chain_pem, &key_pem)
        .map_err(|e| format!("{chain:?} and {key:?}: {e}"))?;
    let uses = Uses {
        hosts: vec!["localhost".into()],
        listeners: vec![("management".into(), TlsProfile::Modern)],
    };
    check_certificate(&certificate, &uses, Trust::Anybody, SystemTime::now()).map_err(|e| {
        format!("{chain:?}: {e}; remove it and {key:?} to create a new one with a new fingerprint")
    })?;
    Ok(certificate)
}

/// A process that does the same at this moment, or that was interrupted after the first
/// file, does no harm: the certificate always fits the key that is there.
fn create(chain: &Path, key: &Path) -> Result<(), Box<dyn Error>> {
    if !key.exists() {
        let new = Zeroizing::new(KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)?.serialize_pem());
        create_file(key, new.as_bytes(), 0o600)?;
    }
    let pem = read_private(key)?;
    let pair = Zeroizing::new(KeyPair::from_pem(std::str::from_utf8(&pem)?)?);
    let mut params = CertificateParams::new(["localhost", "127.0.0.1", "::1"].map(String::from))?;
    params.distinguished_name = DistinguishedName::new();
    params
        .distinguished_name
        .push(DnType::CommonName, "3lisx management");
    params.not_before = OffsetDateTime::now_utc() - Duration::DAY;
    params.not_after = OffsetDateTime::now_utc() + VALIDITY;
    let certificate = params.self_signed(&*pair)?;
    create_file(chain, certificate.pem().as_bytes(), 0o644)?;
    Ok(())
}

/// The SHA-256 hash of a certificate, as browsers and OpenSSL show it.
pub fn fingerprint(certificate: &CertifiedKey) -> String {
    let leaf = certificate.cert.first().map_or(&[][..], |leaf| leaf);
    let hash = digest(&SHA256, leaf);
    let bytes = hash.as_ref().iter().map(|byte| format!("{byte:02X}"));
    bytes.collect::<Vec<_>>().join(":")
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use std::{path::PathBuf, thread};

    use super::*;

    struct Directory(PathBuf);

    impl Directory {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("elisx-{name}-{}", std::process::id()));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn simultaneous_starts_agree_on_one_certificate() {
        for _ in 0..20 {
            let directory = Directory::new("race");
            let all: Vec<_> = thread::scope(|scope| {
                let start = || fingerprint(&load_or_create(&directory.0).unwrap());
                let starts: Vec<_> = (0..4).map(|_| scope.spawn(start)).collect();
                starts.into_iter().map(|s| s.join().unwrap()).collect()
            });
            assert!(all.iter().all(|one| *one == all[0]), "{all:?}");
            assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 2);
        }
    }

    #[test]
    fn expired_or_foreign_certificates_are_refused() {
        let directory = Directory::new("expired");
        load_or_create(&directory.0).unwrap();
        let key = fs::read_to_string(directory.0.join("key.pem")).unwrap();
        let pair = KeyPair::from_pem(&key).unwrap();
        let write = |params: CertificateParams| {
            let pem = params.self_signed(&pair).unwrap().pem();
            fs::write(directory.0.join("certificate.pem"), pem).unwrap();
        };
        let mut expired = CertificateParams::new(vec!["localhost".into()]).unwrap();
        expired.not_after = OffsetDateTime::now_utc() - Duration::DAY;
        write(expired);
        let error = load_or_create(&directory.0).err().unwrap();
        assert!(
            error.contains("expired on") && error.contains("remove it"),
            "{error}"
        );
        write(CertificateParams::new(vec!["other.example".into()]).unwrap());
        let error = load_or_create(&directory.0).err().unwrap();
        assert!(error.contains("does not cover host"), "{error}");
    }

    #[test]
    fn interrupted_creation_is_completed() {
        let directory = Directory::new("interrupted");
        load_or_create(&directory.0).unwrap();
        let key = fs::read(directory.0.join("key.pem")).unwrap();
        fs::remove_file(directory.0.join("certificate.pem")).unwrap();
        load_or_create(&directory.0).unwrap();
        assert_eq!(fs::read(directory.0.join("key.pem")).unwrap(), key);
    }
}
