use std::{
    fs::{self, DirBuilder, File, OpenOptions},
    io::{self, Write},
    path::Path,
};

use elisx_config::{Acme, CertificateFiles, is_private};
use elisx_tls::{CertifiedKey, covers, load_certificate};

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
        replace(&self.acme.account_file(), credentials)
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
        let new = format!("{path}.new");
        write_private(&new, pem.as_bytes())?;
        let certificate = load(&new, hosts)?;
        rename(&new, &path)?;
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

/// A crash leaves either the old or the new content.
fn replace(path: &str, content: &[u8]) -> Result<(), String> {
    let new = format!("{path}.new");
    write_private(&new, content)?;
    rename(&new, path)
}

fn write_private(path: &str, content: &[u8]) -> Result<(), String> {
    let write = || {
        // Left over from a crash, possibly with other permissions.
        match fs::remove_file(path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = private_file().open(path)?;
        file.write_all(content)?;
        file.sync_all()
    };
    write().map_err(|e| format!("cannot write {path:?}: {e}"))
}

fn rename(from: &str, to: &str) -> Result<(), String> {
    let rename = || {
        fs::rename(from, to)?;
        match Path::new(to).parent() {
            // Only Unix can write the change of a directory to disk.
            Some(directory) if cfg!(unix) => File::open(directory)?.sync_all(),
            _ => Ok(()),
        }
    };
    rename().map_err(|e| format!("cannot replace {to:?}: {e}"))
}

fn private_file() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options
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
