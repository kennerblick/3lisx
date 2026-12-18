//! TLS policy and certificate checks, as specified in docs/SECURITY.md.

mod certificate;
mod check;
mod examine;
mod policy;

pub use certificate::{covers, load_certificate, system_roots, validity};
pub use check::check_certificates;
pub use examine::examine;
pub use policy::{client_config, management_config, server_config};
pub use rustls::sign::CertifiedKey;
