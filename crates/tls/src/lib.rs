//! TLS policy and certificate checks, as specified in docs/SECURITY.md.

mod certificate;
mod check;
mod examine;
mod loaded;
mod policy;

pub use certificate::{covers, parse_certificate, system_roots, validity};
pub use check::{Uses, check_certificate, check_certificates};
pub use examine::{Checked, examine};
pub use loaded::LoadedCertificates;
pub use policy::{client_config, management_config, server_config};
pub use rustls::sign::CertifiedKey;

/// Entry point for the fuzzer, only built for it.
#[cfg(fuzzing)]
pub mod fuzzing {
    use std::time::SystemTime;

    use elisx_config::TlsProfile;
    use rustls::pki_types::CertificateDer;

    use crate::{Uses, check, system_roots};

    /// Checks a certificate that has been read from a file or an authority.
    pub fn check_certificate(certificate: &[u8]) {
        let uses = Uses {
            hosts: vec!["a.example".into(), "*.a.example".into()],
            listeners: vec![("https".into(), TlsProfile::default())],
        };
        let chain = [CertificateDer::from(certificate)];
        let now = check::since_epoch(SystemTime::now());
        let _ = check::check_chain(&chain, &uses, &system_roots(), now);
    }
}
