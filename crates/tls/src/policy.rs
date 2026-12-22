use std::sync::Arc;

use elisx_config::{HostMap, TlsProfile};
use rustls::{
    ClientConfig, Error, RootCertStore, ServerConfig, SupportedCipherSuite,
    SupportedProtocolVersion,
    client::Resumption,
    crypto::{
        CryptoProvider, SupportedKxGroup,
        aws_lc_rs::{cipher_suite as suite, default_provider, kx_group},
    },
    server::{ClientHello, ResolvesServerCert, ServerSessionMemoryCache},
    sign::{CertifiedKey, SingleCertAndKey},
    version::{TLS12, TLS13},
};

/// Each visitor leaves two. With more visitors at a time, the oldest are forgotten.
const SESSIONS: usize = 4096;
const SESSIONS_PER_VISITOR: usize = 2;
/// For backends and the authority. The same as without a setting.
const SESSIONS_AS_CLIENT: usize = 256;

// Every list of algorithms is complete, so an update of rustls cannot change what is allowed.
// The other settings are written down below, also where they equal those of rustls. Only the
// ticketer cannot be named: rustls does not make it public, it is off unless somebody switches it
// on, and a test makes sure of it. Ciphers are in order of preference. The order of groups
// only counts for connections to backends: as a server, rustls prefers hybrid groups, then P-384.

const STRICT_GROUPS: &[&dyn SupportedKxGroup] =
    &[kx_group::X25519MLKEM768, kx_group::SECP384R1MLKEM1024];
const HYBRID_P384_GROUPS: &[&dyn SupportedKxGroup] = &[
    kx_group::X25519MLKEM768,
    kx_group::SECP384R1MLKEM1024,
    kx_group::SECP384R1,
];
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
        TlsProfile::HybridP384 => (&[&TLS13], HYBRID_P384_GROUPS, MODERN_SUITES),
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
    Ok(with_options(config))
}

/// Builds the server side for the management address, with the algorithms of the
/// `modern` profile. It has one certificate, whatever name a client uses.
pub fn management_config(certificate: CertifiedKey) -> Result<ServerConfig, Error> {
    let config = ServerConfig::builder_with_provider(provider(MODERN_GROUPS, MODERN_SUITES))
        .with_protocol_versions(&[&TLS13])?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(SingleCertAndKey::from(certificate)));
    Ok(with_options(config))
}

/// Everything besides the algorithms. Sessions are only kept in memory, each listener for
/// itself. The ticketer, which would put them into the hands of clients, stays off.
fn with_options(mut config: ServerConfig) -> ServerConfig {
    config.session_storage = ServerSessionMemoryCache::new(SESSIONS);
    config.send_tls13_tickets = SESSIONS_PER_VISITOR;
    config.ignore_client_order = true;
    config.require_ems = true;
    config.max_early_data_size = 0;
    config.send_half_rtt_data = false;
    config
}

/// Builds the client side for connections to backends, with the algorithms of the
/// `modern` profile.
pub fn client_config(roots: RootCertStore) -> Result<ClientConfig, Error> {
    let config = ClientConfig::builder_with_provider(provider(MODERN_GROUPS, MODERN_SUITES))
        .with_protocol_versions(&[&TLS13])?
        .with_root_certificates(roots)
        .with_no_client_auth();
    Ok(client_options(config))
}

/// Early data could be sent again by an attacker, so it stays off.
fn client_options(mut config: ClientConfig) -> ClientConfig {
    config.resumption = Resumption::in_memory_sessions(SESSIONS_AS_CLIENT);
    config.enable_sni = true;
    config.enable_early_data = false;
    config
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
