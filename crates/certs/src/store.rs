use std::{
    fs::{self, DirBuilder},
    io,
    path::Path,
};

use elisx_config::{
    Acme, CertificateFiles, is_private, new_file, rename_file, replace_file, write_file,
};
use elisx_tls::{CertifiedKey, covers, load_certificate};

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
        let directory = format!("{}/certificates", self.acme.home());
        private_directories()
            .create(&directory)
            .map_err(|e| format!("cannot create {directory:?}: {e}"))
    }

    pub fn account(&self) -> Result<Option<Vec<u8>>, String> {
        let path = self.acme.account_file();
        let error = |e: io::Error| format!("cannot read {path:?}: {e}");
        match is_private(Path::new(&path)) {
            Ok(true) => fs::read(&path).map(Some).map_err(error),
            Ok(false) => Err(format!("{path:?} is accessible to other users")),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(error(e)),
        }
    }

    pub fn save_account(&self, credentials: &[u8]) -> Result<(), String> {
        let path = self.acme.account_file();
        replace_file(Path::new(&path), credentials, PRIVATE)
            .map_err(|e| format!("cannot write {path:?}: {e}"))
    }

    /// The stored certificate, if it can be used for all these hosts.
    pub fn certificate(&self, name: &str, hosts: &[String]) -> Option<CertifiedKey> {
        let path = self.acme.certificate_file(name);
        if !is_private(Path::new(&path)).unwrap_or(false) {
            return None;
        }
        load(&path, hosts).ok()
    }

    /// Replaces the stored certificate, but only by one that can be used.
    pub fn save_certificate(
        &self,
        name: &str,
        hosts: &[String],
        pem: &str,
    ) -> Result<CertifiedKey, String> {
        let path = self.acme.certificate_file(name);
        let error = |e: io::Error| format!("cannot write {path:?}: {e}");
        let new = new_file(Path::new(&path));
        write_file(&new, pem.as_bytes(), PRIVATE).map_err(error)?;
        let certificate = load(&new.to_string_lossy(), hosts)?;
        rename_file(&new, Path::new(&path)).map_err(error)?;
        Ok(certificate)
    }
}

fn load(path: &str, hosts: &[String]) -> Result<CertifiedKey, String> {
    let certificate = load_certificate(&CertificateFiles {
        chain: path.into(),
        key: path.into(),
    })?;
    match hosts.iter().find(|host| !covers(&certificate, host)) {
        Some(host) => Err(format!("the certificate does not cover {host:?}")),
        None => Ok(certificate),
    }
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
    use std::os::unix::fs::PermissionsExt;

    use rcgen::{CertificateParams, KeyPair};

    use super::*;

    fn pem(host: &str) -> String {
        let key = KeyPair::generate().unwrap();
        let params = CertificateParams::new(vec![host.into()]).unwrap();
        key.serialize_pem() + &params.self_signed(&key).unwrap().pem()
    }

    #[test]
    fn only_usable_certificates_replace_the_old_one() {
        let storage = std::env::temp_dir().join(format!("elisx-store-{}", std::process::id()));
        let acme = Acme {
            directory: "https://ca.example/dir".into(),
            terms_of_service_agreed: true,
            storage: storage.to_str().unwrap().into(),
        };
        let store = Store::new(&acme);
        let (a, b) = (["a.example".to_owned()], ["b.example".to_owned()]);
        let path = acme.certificate_file("site");
        let mode = |path: &str| fs::metadata(path).unwrap().permissions().mode() & 0o777;

        store.create().unwrap();
        store.create().unwrap();
        assert!(store.certificate("site", &a).is_none());
        assert!(store.account().unwrap().is_none());

        let good = pem("a.example");
        store.save_certificate("site", &a, &good).unwrap();
        let mismatched = KeyPair::generate().unwrap().serialize_pem()
            + good.split_once("-----END PRIVATE KEY-----\n").unwrap().1;
        for bad in [pem("b.example"), mismatched, String::new()] {
            assert!(store.save_certificate("site", &a, &bad).is_err());
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), good);
        assert!(store.certificate("site", &a).is_some());
        assert!(store.certificate("site", &b).is_none());

        store.save_account(b"secret").unwrap();
        assert_eq!(store.account().unwrap().unwrap(), b"secret");
        assert_eq!(mode(&path), 0o600);
        assert_eq!(mode(&acme.account_file()), 0o600);
        assert_eq!(mode(&acme.home()), 0o700);

        let readable = fs::Permissions::from_mode(0o644);
        fs::set_permissions(&path, readable.clone()).unwrap();
        fs::set_permissions(acme.account_file(), readable).unwrap();
        assert!(store.certificate("site", &a).is_none());
        assert!(store.account().is_err());
        fs::remove_dir_all(storage).unwrap();
    }
}
