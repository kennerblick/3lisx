//! TLS policy and certificate checks, as specified in docs/SECURITY.md.

mod certificate;
mod check;
mod examine;
mod loaded;
mod policy;

pub use certificate::{acme_roots, covers, parse_certificate, system_roots, validity};
pub use check::{Trust, Uses, check_certificate, check_certificates};
pub use examine::{Checked, examine};
pub use loaded::LoadedCertificates;
pub use policy::{client_config, management_config, server_config};
pub use rustls::sign::CertifiedKey;

/// Entry point for the fuzzer, only built for it.
#[cfg(fuzzing)]
pub mod fuzzing {
    pub use crate::check::check_fuzzed;
}
