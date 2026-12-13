use std::sync::Arc;

use elisx_config::{HostMap, TlsProfile};
use rustls::{
    ClientConfig, Error, RootCertStore, ServerConfig, SupportedCipherSuite,
    SupportedProtocolVersion,
    crypto::{
        CryptoProvider, SupportedKxGroup,
        aws_lc_rs::{cipher_suite as suite, default_provider, kx_group},
    },
    server::{ClientHello, ResolvesServerCert},
    sign::{CertifiedKey, SingleCertAndKey},
    version::{TLS12, TLS13},
};

// Every list is complete and in order of preference. Nothing is taken over from
// the library defaults, so an update of rustls cannot change the policy.

const STRICT_GROUPS: &[&dyn SupportedKxGroup] =
    &[kx_group::X25519MLKEM768, kx_group::SECP384R1MLKEM1024];
const MODERN_GROUPS: &[&dyn SupportedKxGroup] = &[
    kx_group::X25519MLKEM768,
    kx_group::SECP384R1MLKEM1024,
    kx_group::X25519,
    kx_group::SECP384R1,
];
const COMPATIBILITY_GROUPS: &[&dyn SupportedKxGroup] = &[
    kx_group::X25519MLKEM768,
    kx_group::SECP384R1MLKEM1024,
    kx_group::X25519,
    kx_group::SECP384R1,
    kx_group::SECP256R1,
];

const STRICT_SUITES: &[SupportedCipherSuite] = &[
    suite::TLS13_AES_256_GCM_SHA384,
    suite::TLS13_CHACHA20_POLY1305_SHA256,
];
const MODERN_SUITES: &[SupportedCipherSuite] = &[
    suite::TLS13_AES_256_GCM_SHA384,
    suite::TLS13_CHACHA20_POLY1305_SHA256,
    suite::TLS13_AES_128_GCM_SHA256,
];
const COMPATIBILITY_SUITES: &[SupportedCipherSuite] = &[
    suite::TLS13_AES_256_GCM_SHA384,
    suite::TLS13_CHACHA20_POLY1305_SHA256,
    suite::TLS13_AES_128_GCM_SHA256,
    suite::TLS_ECDHE_ECDSA_WITH_AES_256_GCM_SHA384,
    suite::TLS_ECDHE_ECDSA_WITH_CHACHA20_POLY1305_SHA256,
    suite::TLS_ECDHE_ECDSA_WITH_AES_128_GCM_SHA256,
    suite::TLS_ECDHE_RSA_WITH_AES_256_GCM_SHA384,
    suite::TLS_ECDHE_RSA_WITH_CHACHA20_POLY1305_SHA256,
    suite::TLS_ECDHE_RSA_WITH_AES_128_GCM_SHA256,
];

/// Builds the server side of a profile. The certificates must have passed
/// [`check_certificates`](crate::check_certificates). Clients that ask for another
/// host, or for none, are refused.
pub fn server_config(
    profile: TlsProfile,
    certificates: HostMap<Arc<CertifiedKey>>,
) -> Result<ServerConfig, Error> {
    let (versions, groups, suites): (&[&SupportedProtocolVersion], _, _) = match profile {
        TlsProfile::Strict => (&[&TLS13], STRICT_GROUPS, STRICT_SUITES),
        TlsProfile::Modern => (&[&TLS13], MODERN_GROUPS, MODERN_SUITES),
        TlsProfile::Compatibility => (
            &[&TLS13, &TLS12],
            COMPATIBILITY_GROUPS,
            COMPATIBILITY_SUITES,
        ),
    };
    let config = ServerConfig::builder_with_provider(provider(groups, suites))
        .with_protocol_versions(versions)?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(ByServerName(certificates)));
    Ok(config)
}

/// Builds the server side for the management address, with the algorithms of the
/// `modern` profile. It has one certificate, whatever name a client uses.
pub fn management_config(certificate: CertifiedKey) -> Result<ServerConfig, Error> {
    let config = ServerConfig::builder_with_provider(provider(MODERN_GROUPS, MODERN_SUITES))
        .with_protocol_versions(&[&TLS13])?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(SingleCertAndKey::from(certificate)));
    Ok(config)
}

/// Builds the client side for connections to backends, with the algorithms of the
/// `modern` profile.
pub fn client_config(roots: RootCertStore) -> Result<ClientConfig, Error> {
    let config = ClientConfig::builder_with_provider(provider(MODERN_GROUPS, MODERN_SUITES))
        .with_protocol_versions(&[&TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(config)
}

fn provider(
    groups: &[&'static dyn SupportedKxGroup],
    suites: &[SupportedCipherSuite],
) -> Arc<CryptoProvider> {
    Arc::new(CryptoProvider {
        cipher_suites: suites.to_vec(),
        kx_groups: groups.to_vec(),
        ..default_provider()
    })
}

#[derive(Debug)]
struct ByServerName(HostMap<Arc<CertifiedKey>>);

impl ResolvesServerCert for ByServerName {
    fn resolve(&self, hello: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
        self.0.get(hello.server_name()?).cloned()
    }
}
