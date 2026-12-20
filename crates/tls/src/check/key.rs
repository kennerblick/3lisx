use elisx_config::TlsProfile;
use x509_parser::{certificate::X509Certificate, public_key::PublicKey};

use super::{Finding, error, warning};

pub(super) fn check_key(
    leaf: &X509Certificate,
    listeners: &[(String, TlsProfile)],
) -> Vec<Finding> {
    let key = KeyKind::of(leaf);
    let mut findings = Vec::new();
    for (listener, profile) in listeners {
        if !key.allowed_by(*profile) {
            findings.push(error(format!(
                "{key} key is not allowed by TLS profile {:?} of listener {listener:?}",
                profile_name(*profile)
            )));
        }
    }
    if matches!(key, KeyKind::MlDsa(_)) {
        findings.push(warning(
            "most clients, including browsers, do not accept ML-DSA certificates yet",
        ));
    }
    findings
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyKind {
    Rsa(usize),
    P256,
    P384,
    /// Parameter set 44, 65 or 87.
    MlDsa(u8),
    Other,
}

impl KeyKind {
    fn of(certificate: &X509Certificate) -> Self {
        let key = certificate.public_key();
        match key.algorithm.algorithm.to_id_string().as_str() {
            "1.2.840.113549.1.1.1" => match key.parsed() {
                Ok(PublicKey::RSA(rsa)) => Self::Rsa(rsa.key_size()),
                _ => Self::Other,
            },
            "1.2.840.10045.2.1" => {
                let curve = key
                    .algorithm
                    .parameters
                    .as_ref()
                    .and_then(|p| p.as_oid().ok());
                match curve.map(|c| c.to_id_string()).as_deref() {
                    Some("1.2.840.10045.3.1.7") => Self::P256,
                    Some("1.3.132.0.34") => Self::P384,
                    _ => Self::Other,
                }
            }
            "2.16.840.1.101.3.4.3.17" => Self::MlDsa(44),
            "2.16.840.1.101.3.4.3.18" => Self::MlDsa(65),
            "2.16.840.1.101.3.4.3.19" => Self::MlDsa(87),
            _ => Self::Other,
        }
    }

    fn allowed_by(self, profile: TlsProfile) -> bool {
        match self {
            Self::P384 | Self::MlDsa(65 | 87) => true,
            Self::P256 => profile != TlsProfile::Strict,
            Self::Rsa(bits) => match profile {
                TlsProfile::Strict => false,
                TlsProfile::HybridP384 | TlsProfile::Modern => bits >= 3072,
                TlsProfile::Compatibility => bits >= 2048,
            },
            Self::MlDsa(_) | Self::Other => false,
        }
    }
}

impl std::fmt::Display for KeyKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Rsa(bits) => write!(f, "RSA {bits}-bit"),
            Self::P256 => f.write_str("ECDSA P-256"),
            Self::P384 => f.write_str("ECDSA P-384"),
            Self::MlDsa(set) => write!(f, "ML-DSA-{set}"),
            Self::Other => f.write_str("this type of"),
        }
    }
}

fn profile_name(profile: TlsProfile) -> &'static str {
    match profile {
        TlsProfile::Strict => "strict",
        TlsProfile::HybridP384 => "hybrid-p384",
        TlsProfile::Modern => "modern",
        TlsProfile::Compatibility => "compatibility",
    }
}
