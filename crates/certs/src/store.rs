#[cfg(unix)]
use std::fs;
use std::{fs::DirBuilder, io::ErrorKind, path::Path, time::SystemTime};

use elisx_config::{Acme, read_private, replace_file};
use elisx_tls::{CertifiedKey, Uses, check_certificate, parse_certificate};
use zeroize::Zeroizing;

const PRIVATE: u32 = 0o600;

/// Accounts, keys and certificates of one authority. Only the owner has access.
pub struct Store {
    acme: Acme,
}

impl Store {
    pub fn new(acme: &Acme) -> Self {
        Self { acme: acme.clone() }
    }

    pub fn create(&self) -> Result<(), String> {
        let home = self.acme.home();
        let directory = format!("{home}/certificates");
        private_directories()
            .create(&directory)
            .map_err(|e| format!("cannot create {directory:?}: {e}"))?;
        check_directory(&self.acme.storage, 0o022)?;
        check_directory(&home, 0o077)?;
        check_directory(&directory, 0o077)
    }

    pub fn account(&self) -> Result<Option<Zeroizing<Vec<u8>>>, String> {
        let path = self.acme.account_file();
        match read_private(Path::new(&path)) {
            Ok(credentials) => Ok(Some(credentials)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(format!("cannot read {path:?}: {e}")),
        }
    }

    pub fn save_account(&self, credentials: &[u8]) -> Result<(), String> {
        let path = self.acme.account_file();
        replace_file(Path::new(&path), credentials, PRIVATE)
            .map_err(|e| format!("cannot write {path:?}: {e}"))
    }

    /// The stored certificate, if it can be used for all of this.
    pub fn certificate(&self, name: &str, uses: &Uses) -> Option<CertifiedKey> {
        let pem = read_private(Path::new(&self.acme.certificate_file(name))).ok()?;
        usable(&pem, uses).ok()
    }

    /// Replaces the stored certificate, but only by one that can be used.
    pub fn save_certificate(
        &self,
        name: &str,
        uses: &Uses,
        pem: &str,
    ) -> Result<CertifiedKey, String> {
        let certificate = usable(pem.as_bytes(), uses)
            .map_err(|e| format!("the new certificate is of no use: {e}"))?;
        let path = self.acme.certificate_file(name);
        replace_file(Path::new(&path), pem.as_bytes(), PRIVATE)
            .map_err(|e| format!("cannot write {path:?}: {e}"))?;
        Ok(certificate)
    }
}

fn usable(pem: &[u8], uses: &Uses) -> Result<CertifiedKey, String> {
    let certificate = parse_certificate(pem, pem)?;
    check_certificate(&certificate, uses, SystemTime::now())?;
    Ok(certificate)
}

/// Whoever can write to a directory, or put a link in its place, can exchange the keys there.
#[cfg(unix)]
fn check_directory(path: &str, forbidden: u32) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;

    let meta = fs::symlink_metadata(path).map_err(|e| format!("cannot access {path:?}: {e}"))?;
    if !meta.is_dir() {
        return Err(format!("{path:?} is a link or no directory"));
    }
    if meta.uid() != rustix::process::geteuid().as_raw() {
        return Err(format!(
            "{path:?} does not belong to the user that runs 3lisx"
        ));
    }
    if meta.mode() & forbidden != 0 {
        return Err(format!(
            "{path:?} is accessible to other users, run chmod 700 on it"
        ));
    }
    Ok(())
}

/// Only for development.
#[cfg(not(unix))]
fn check_directory(_: &str, _: u32) -> Result<(), String> {
    Ok(())
}

fn private_directories() -> DirBuilder {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
}

#[cfg(unix)]
#[cfg(test)]
mod tests {
    use std::{
        fs::Permissions,
        os::unix::fs::{PermissionsExt, symlink},
    };

    use elisx_config::TlsProfile;
    use rcgen::{
        CertificateParams, KeyPair, PKCS_ECDSA_P256_SHA256, PKCS_ECDSA_P384_SHA384,
        SignatureAlgorithm, date_time_ymd,
    };

    use super::*;

    /// Removes its directory at the end.
    struct Storage(Acme);

    impl Storage {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("elisx-{name}-{}", std::process::id()));
            Self(Acme {
                directory: "https://ca.example/dir".into(),
                terms_of_service_agreed: true,
                storage: path.to_str().unwrap().into(),
            })
        }
    }

    impl Drop for Storage {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.storage);
        }
    }

    fn uses(host: &str) -> Uses {
        Uses {
            hosts: vec![host.into()],
            listeners: vec![("https".into(), TlsProfile::Strict)],
        }
    }

    fn params(host: &str) -> CertificateParams {
        CertificateParams::new(vec![host.into()]).unwrap()
    }

    fn pem_with(params: CertificateParams, algorithm: &'static SignatureAlgorithm) -> String {
        let key = KeyPair::generate_for(algorithm).unwrap();
        key.serialize_pem() + &params.self_signed(&key).unwrap().pem()
    }

    fn pem(host: &str) -> String {
        pem_with(params(host), &PKCS_ECDSA_P384_SHA384)
    }

    #[test]
    fn only_usable_certificates_replace_the_old_one() {
        let storage = Storage::new("store");
        let store = Store::new(&storage.0);
        let (a, b) = (uses("a.example"), uses("b.example"));
        store.create().unwrap();
        assert!(store.certificate("site", &a).is_none());
        let good = pem("a.example");
        store.save_certificate("site", &a, &good).unwrap();

        let mut expired = params("a.example");
        expired.not_after = date_time_ymd(2020, 1, 1);
        let mut future = params("a.example");
        future.not_before = date_time_ymd(4000, 1, 1);
        let without_key = good
            .split_once("-----END PRIVATE KEY-----")
            .unwrap()
            .1
            .trim_start();
        let other_key = KeyPair::generate().unwrap().serialize_pem();
        for (bad, reason) in [
            (pem("b.example"), "does not cover host"),
            (pem_with(expired, &PKCS_ECDSA_P384_SHA384), "expired on"),
            (
                pem_with(future, &PKCS_ECDSA_P384_SHA384),
                "not valid before",
            ),
            (
                pem_with(params("a.example"), &PKCS_ECDSA_P256_SHA256),
                "not allowed by TLS profile",
            ),
            (good.clone() + &pem("c.example"), "is not a CA certificate"),
            (other_key + without_key, "does not belong"),
            (String::new(), "no PEM certificate"),
        ] {
            let error = store.save_certificate("site", &a, &bad).err().unwrap();
            assert!(error.contains(reason), "{error}");
        }
        let path = storage.0.certificate_file("site");
        assert_eq!(fs::read_to_string(&path).unwrap(), good);
        assert!(store.certificate("site", &a).is_some());
        assert!(store.certificate("site", &b).is_none());
    }

    #[test]
    fn only_private_files_are_used() {
        let storage = Storage::new("files");
        let store = Store::new(&storage.0);
        let a = uses("a.example");
        let path = storage.0.certificate_file("site");
        let mode = |path: &str| fs::metadata(path).unwrap().permissions().mode() & 0o777;
        store.create().unwrap();
        assert!(store.account().unwrap().is_none());
        store.save_account(b"secret").unwrap();
        store
            .save_certificate("site", &a, &pem("a.example"))
            .unwrap();
        assert_eq!(store.account().unwrap().unwrap().as_slice(), b"secret");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&storage.0.account_file()), 0o600);
        assert_eq!(mode(&storage.0.home()), 0o700);

        for file in [path, storage.0.account_file()] {
            let elsewhere = format!("{file}.real");
            fs::rename(&file, &elsewhere).unwrap();
            symlink(&elsewhere, &file).unwrap();
        }
        assert!(store.certificate("site", &a).is_none());
        assert!(store.account().is_err());
    }

    #[test]
    fn directories_belong_to_nobody_else() {
        let storage = Storage::new("directories");
        let store = Store::new(&storage.0);
        store.create().unwrap();
        store.create().unwrap();
        let home = storage.0.home();
        let allow = |path: &str, mode| fs::set_permissions(path, Permissions::from_mode(mode));

        allow(&home, 0o750).unwrap();
        assert!(store.create().unwrap_err().contains("accessible to other"));
        allow(&home, 0o700).unwrap();
        allow(&storage.0.storage, 0o777).unwrap();
        assert!(store.create().unwrap_err().contains("accessible to other"));
        allow(&storage.0.storage, 0o755).unwrap();
        store.create().unwrap();

        let elsewhere = format!("{home}.real");
        fs::rename(&home, &elsewhere).unwrap();
        symlink(&elsewhere, &home).unwrap();
        assert!(store.create().unwrap_err().contains("is a link"));
        if rustix::process::geteuid().as_raw() != 0 {
            let error = check_directory("/usr", 0o022).unwrap_err();
            assert!(error.contains("does not belong"), "{error}");
        }
    }
}
