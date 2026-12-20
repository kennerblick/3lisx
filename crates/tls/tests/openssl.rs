//! Negotiates every entry of the profile table in docs/SECURITY.md with OpenSSL,
//! an implementation that shares no code with rustls. Needs OpenSSL 3.5 or later.
#![allow(clippy::unwrap_used)]

use std::{
    net::TcpListener,
    process::{Command, Stdio},
    sync::Arc,
    thread,
    time::Duration,
};

use elisx_config::TlsProfile::{self, Compatibility, HybridP384, Modern, Strict};
use rcgen::{
    CertificateParams, KeyPair, PKCS_ECDSA_P384_SHA384, PKCS_ML_DSA_65, PKCS_RSA_SHA256, RsaKeySize,
};
use rustls::{
    ServerConfig, ServerConnection, crypto::aws_lc_rs::default_provider, pki_types::PrivateKeyDer,
    sign::CertifiedKey,
};

const PROFILES: [TlsProfile; 4] = [Strict, HybridP384, Modern, Compatibility];

fn config(profile: TlsProfile, key: &KeyPair) -> Arc<ServerConfig> {
    let certificate = CertificateParams::new(vec!["localhost".into()])
        .unwrap()
        .self_signed(key)
        .unwrap();
    let key = PrivateKeyDer::try_from(key.serialize_der()).unwrap();
    let certified =
        CertifiedKey::from_der(vec![certificate.der().clone()], key, &default_provider()).unwrap();
    let certificates = [("localhost".to_owned(), Arc::new(certified))];
    Arc::new(elisx_tls::server_config(profile, certificates.into_iter().collect()).unwrap())
}

fn p384() -> KeyPair {
    KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap()
}

/// What the server negotiated as "version group cipher", or `None` when it
/// refused the client as incompatible. Any other failure fails the test, so a
/// client that sends nothing cannot pass for a refused one.
fn handshake(config: &Arc<ServerConfig>, client: &[&str]) -> Option<String> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let mut connection = ServerConnection::new(config.clone()).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let limit = Some(Duration::from_secs(20));
        stream.set_read_timeout(limit).unwrap();
        while connection.is_handshaking() {
            if let Err(e) = connection.complete_io(&mut stream) {
                let reason = e.get_ref().and_then(|e| e.downcast_ref());
                assert!(
                    matches!(reason, Some(rustls::Error::PeerIncompatible(_))),
                    "unexpected handshake error: {e:?}"
                );
                return None;
            }
        }
        let version = connection.protocol_version()?;
        let group = connection.negotiated_key_exchange_group()?.name();
        let cipher = connection.negotiated_cipher_suite()?.suite();
        Some(format!("{version:?} {group:?} {cipher:?}"))
    });
    let output = Command::new("openssl")
        .args(["s_client", "-connect", &address, "-servername", "localhost"])
        .args(client)
        .stdin(Stdio::null())
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    // Without this a typo or an old OpenSSL would look like a refused handshake.
    assert!(
        stderr.contains("Connecting to") || stderr.contains("CONNECTED"),
        "openssl s_client {client:?} did not connect: {stderr}"
    );
    server.join().unwrap()
}

/// Tries `option value` for every row and compares the outcome with the profiles
/// that allow it. Successful handshakes must have used the expected name.
fn matrix(key: &KeyPair, base: &[&str], option: &str, rows: &[(&str, &str, &[TlsProfile])]) {
    for profile in PROFILES {
        let config = config(profile, key);
        for (value, name, allowed) in rows {
            let mut client = base.to_vec();
            client.extend([option, value]);
            let result = handshake(&config, &client);
            assert_eq!(
                result.is_some(),
                allowed.contains(&profile),
                "{profile:?} {value}: {result:?}"
            );
            if let Some(result) = result {
                assert!(result.contains(name), "{profile:?} {value}: {result}");
            }
        }
    }
}

#[test]
fn openssl_is_recent_enough() {
    let output = Command::new("openssl")
        .args(["list", "-kem-algorithms"])
        .output()
        .unwrap();
    let list = String::from_utf8_lossy(&output.stdout);
    assert!(
        list.contains("X25519MLKEM768"),
        "these tests need OpenSSL 3.5 or later in PATH"
    );
}

#[test]
fn key_exchange_groups() {
    let hybrid: &[TlsProfile] = &PROFILES;
    matrix(
        &p384(),
        &["-tls1_3"],
        "-groups",
        &[
            ("X25519MLKEM768", "X25519MLKEM768", hybrid),
            ("SecP384r1MLKEM1024", "secp384r1MLKEM1024", hybrid),
            ("X25519", "X25519", &[Modern, Compatibility]),
            ("P-384", "secp384r1 ", &[HybridP384, Modern, Compatibility]),
            ("P-256", "secp256r1", &[Compatibility]),
            ("SecP256r1MLKEM768", "", &[]),
            ("MLKEM768", "", &[]),
            ("P-521", "", &[]),
        ],
    );
}

#[test]
fn hybrid_key_exchange_is_preferred() {
    let client = ["-groups", "P-256:X25519:X25519MLKEM768"];
    for profile in PROFILES {
        let result = handshake(&config(profile, &p384()), &client).unwrap();
        assert!(result.contains("X25519MLKEM768"), "{profile:?}: {result}");
    }
}

/// Like a browser without hybrid key exchange, the client sends only a key for X25519 at first.
/// The order comes from rustls, not from the profile.
#[test]
fn p384_is_preferred_to_x25519() {
    let client = ["-groups", "X25519:P-384"];
    let group = |profile| handshake(&config(profile, &p384()), &client);
    for profile in [HybridP384, Modern, Compatibility] {
        let result = group(profile).unwrap();
        assert!(result.contains("secp384r1 "), "{profile:?}: {result}");
    }
    assert_eq!(group(Strict), None);
}

#[test]
fn tls13_ciphers() {
    matrix(
        &p384(),
        &["-tls1_3"],
        "-ciphersuites",
        &[
            (
                "TLS_AES_256_GCM_SHA384",
                "TLS13_AES_256_GCM_SHA384",
                &PROFILES,
            ),
            (
                "TLS_CHACHA20_POLY1305_SHA256",
                "TLS13_CHACHA20_POLY1305_SHA256",
                &PROFILES,
            ),
            (
                "TLS_AES_128_GCM_SHA256",
                "TLS13_AES_128_GCM_SHA256",
                &[HybridP384, Modern, Compatibility],
            ),
            ("TLS_AES_128_CCM_SHA256", "", &[]),
        ],
    );
}

#[test]
fn tls12_only_in_compatibility() {
    let rsa = KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, RsaKeySize::_3072).unwrap();
    for (key, name) in [(p384(), "ECDSA"), (rsa, "RSA")] {
        let suite = |cipher: &str| format!("ECDHE-{name}-{cipher}");
        matrix(
            &key,
            &["-tls1_2"],
            "-cipher",
            &[
                (&suite("AES256-GCM-SHA384"), "TLSv1_2", &[Compatibility]),
                (&suite("AES128-GCM-SHA256"), "TLSv1_2", &[Compatibility]),
                (&suite("CHACHA20-POLY1305"), "TLSv1_2", &[Compatibility]),
                (&suite("AES256-SHA384"), "", &[]),
            ],
        );
    }
}

#[test]
fn server_chooses_the_cipher() {
    let client = [
        "-ciphersuites",
        "TLS_AES_128_GCM_SHA256:TLS_CHACHA20_POLY1305_SHA256:TLS_AES_256_GCM_SHA384",
    ];
    let result = handshake(&config(Modern, &p384()), &client).unwrap();
    assert!(result.contains("AES_256"), "{result}");
    let client = [
        "-tls1_2",
        "-cipher",
        "ECDHE-ECDSA-AES128-GCM-SHA256:ECDHE-ECDSA-AES256-GCM-SHA384",
    ];
    let result = handshake(&config(Compatibility, &p384()), &client).unwrap();
    assert!(result.contains("AES_256"), "{result}");
}

/// Without this extension, the triple handshake attack (CVE-2015-6112) is possible.
#[test]
fn tls12_needs_the_extended_master_secret() {
    let config = config(Compatibility, &p384());
    assert!(handshake(&config, &["-tls1_2"]).is_some());
    assert_eq!(handshake(&config, &["-tls1_2", "-no_ems"]), None);
}

#[test]
fn nothing_is_sent_early_and_no_session_leaves_the_server() {
    let all = PROFILES.map(|profile| config(profile, &p384()));
    for config in &all {
        assert_eq!(config.max_early_data_size, 0);
        assert!(!config.send_half_rtt_data);
        assert!(!config.ticketer.enabled());
        assert!(config.session_storage.can_cache());
    }
    // Each listener has its own sessions.
    all[0].session_storage.put(vec![1], vec![2]);
    assert!(all[0].session_storage.get(&[1]).is_some());
    assert!(all[1].session_storage.get(&[1]).is_none());
}

#[test]
fn old_protocols_are_refused() {
    // Security level 0 makes OpenSSL offer them at all.
    for version in ["-tls1", "-tls1_1"] {
        for profile in PROFILES {
            let client = [version, "-cipher", "ALL:@SECLEVEL=0"];
            assert_eq!(handshake(&config(profile, &p384()), &client), None);
        }
    }
}

#[test]
fn ml_dsa_certificate() {
    let key = KeyPair::generate_for(&PKCS_ML_DSA_65).unwrap();
    for profile in PROFILES {
        let result = handshake(&config(profile, &key), &["-sigalgs", "mldsa65"]);
        assert!(result.is_some(), "{profile:?}");
    }
}
