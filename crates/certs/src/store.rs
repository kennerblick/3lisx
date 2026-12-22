use std::{fs::DirBuilder, io::ErrorKind, path::Path, time::SystemTime};

use elisx_config::{Acme, check_directory, read_private, replace_file};
use elisx_tls::{CertifiedKey, Trust, Uses, acme_roots, check_certificate, parse_certificate};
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
        check_directory(Path::new(&self.acme.storage), 0o022)?;
        check_directory(Path::new(&home), 0o077)?;
        check_directory(Path::new(&directory), 0o077)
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
        usable(&self.acme, &pem, uses).ok()
    }

    /// Replaces the stored certificate, but only by one that can be used.
    pub fn save_certificate(
        &self,
        name: &str,
        uses: &Uses,
        pem: &str,
    ) -> Result<CertifiedKey, String> {
        let certificate = usable(&self.acme, pem.as_bytes(), uses)
            .map_err(|e| format!("the new certificate is of no use: {e}"))?;
        let path = self.acme.certificate_file(name);
        replace_file(Path::new(&path), pem.as_bytes(), PRIVATE)
            .map_err(|e| format!("cannot write {path:?}: {e}"))?;
        Ok(certificate)
    }
}

/// Read again for each one, so that a change of the file counts at once.
fn usable(acme: &Acme, pem: &[u8], uses: &Uses) -> Result<CertifiedKey, String> {
    let certificate = parse_certificate(pem, pem)?;
    let roots = acme_roots(acme)?;
    check_certificate(
        &certificate,
        uses,
        Trust::Required(&roots),
        SystemTime::now(),
    )?;
    Ok(certificate)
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
        fs::{self, Permissions},
        os::unix::fs::{PermissionsExt, symlink},
    };

    use elisx_config::TlsProfile;
    use rcgen::{
        BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, PKCS_ECDSA_P256_SHA256,
        PKCS_ECDSA_P384_SHA384, SignatureAlgorithm, date_time_ymd,
    };

    use super::*;

    /// Removes its directory at the end. Trusts the roots of `authority()`.
    struct Storage(Acme);

    impl Storage {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("elisx-{name}-{}", std::process::id()));
            let roots = format!("{}.roots", path.display());
            fs::write(&roots, authority().0.pem()).unwrap();
            Self(Acme {
                directory: "https://ca.example/dir".into(),
                terms_of_service_agreed: true,
                storage: path.to_str().unwrap().into(),
                roots: Some(roots),
            })
        }
    }

    /// The same for each call, as an authority is.
    fn authority() -> (rcgen::Certificate, Issuer<'static, KeyPair>) {
        authority_named("authority")
    }

    fn authority_named(name: &str) -> (rcgen::Certificate, Issuer<'static, KeyPair>) {
        use std::{collections::HashMap, sync::Mutex};
        static KEYS: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
        let mut keys = KEYS.lock().unwrap();
        let keys = keys.get_or_insert_default();
        let pem = keys.entry(name.into()).or_insert_with(|| {
            KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384)
                .unwrap()
                .serialize_pem()
        });
        let key = KeyPair::from_pem(pem).unwrap();
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.distinguished_name.push(DnType::CommonName, name);
        let certificate = params.self_signed(&key).unwrap();
        (certificate, Issuer::new(params, key))
    }

    impl Drop for Storage {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0.storage);
            let _ = fs::remove_file(self.0.roots.as_ref().unwrap());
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
        signed_by(params, algorithm, &authority().1)
    }

    fn signed_by(
        params: CertificateParams,
        algorithm: &'static SignatureAlgorithm,
        issuer: &Issuer<'_, KeyPair>,
    ) -> String {
        let key = KeyPair::generate_for(algorithm).unwrap();
        key.serialize_pem() + &params.signed_by(&key, issuer).unwrap().pem()
    }

    /// Has the name of the authority, but may not issue certificates.
    fn named_like_the_authority() -> String {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
        let mut params = CertificateParams::new(Vec::new()).unwrap();
        params
            .distinguished_name
            .push(DnType::CommonName, "authority");
        params.self_signed(&key).unwrap().pem()
    }

    fn self_signed(host: &str) -> String {
        let key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
        key.serialize_pem() + &params(host).self_signed(&key).unwrap().pem()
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
            (
                self_signed("a.example"),
                "does not lead to a root of the authority",
            ),
            (
                signed_by(
                    params("a.example"),
                    &PKCS_ECDSA_P384_SHA384,
                    &authority_named("other").1,
                ),
                "does not lead to a root of the authority",
            ),
            (
                pem_with(
                    CertificateParams::new(vec!["a.example".into(), "b.example".into()]).unwrap(),
                    &PKCS_ECDSA_P384_SHA384,
                ),
                "also names b.example, which was not ordered",
            ),
            (pem_with(expired, &PKCS_ECDSA_P384_SHA384), "expired on"),
            (
                pem_with(future, &PKCS_ECDSA_P384_SHA384),
                "not valid before",
            ),
            (
                pem_with(params("a.example"), &PKCS_ECDSA_P256_SHA256),
                "not allowed by TLS profile",
            ),
            (
                good.clone() + &named_like_the_authority(),
                "is not a CA certificate",
            ),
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
    fn roots_that_others_can_change_are_not_trusted() {
        let storage = Storage::new("roots");
        let store = Store::new(&storage.0);
        store.create().unwrap();
        let roots = storage.0.roots.clone().unwrap();
        fs::set_permissions(&roots, Permissions::from_mode(0o664)).unwrap();
        let error = store.save_certificate("site", &uses("a.example"), &pem("a.example"));
        assert!(error.unwrap_err().contains("allow too much"));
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
            let error = check_directory(Path::new("/usr"), 0o022).unwrap_err();
            assert!(error.contains("does not belong"), "{error}");
        }
    }
}
