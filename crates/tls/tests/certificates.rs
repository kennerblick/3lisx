//! One test per certificate check. All keys are generated while the test runs.
#![allow(clippy::unwrap_used)]

use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU32, Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use elisx_config::{Problem, Severity};
use elisx_tls::check_certificates;
use rcgen::{
    BasicConstraints, CertificateParams, DnType, IsCa, Issuer, KeyPair, PKCS_ECDSA_P256_SHA256,
    PKCS_ECDSA_P384_SHA384, PKCS_ED25519, PKCS_ML_DSA_44, PKCS_ML_DSA_65, PKCS_RSA_SHA256,
    RsaKeySize, SignatureAlgorithm, date_time_ymd,
};
use rustls::RootCertStore;

/// 2026-07-02, about the middle of the certificates' year.
const NOW: u64 = 1_782_950_400;
const HOSTS: &str = "\"example.com\", \"*.example.com\"";
const SANS: [&str; 2] = ["example.com", "*.example.com"];

/// Root, intermediate and server certificate.
struct Pki {
    root: rcgen::Certificate,
    intermediate: rcgen::Certificate,
    leaf: rcgen::Certificate,
    key: KeyPair,
}

fn params(name: &str, sans: &[&str]) -> CertificateParams {
    let sans: Vec<String> = sans.iter().map(ToString::to_string).collect();
    let mut params = CertificateParams::new(sans).unwrap();
    params.distinguished_name.push(DnType::CommonName, name);
    params.not_before = date_time_ymd(2026, 1, 1);
    params.not_after = date_time_ymd(2027, 1, 1);
    params
}

fn ca(name: &str) -> CertificateParams {
    let mut params = params(name, &[]);
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params
}

fn key(algorithm: &'static SignatureAlgorithm) -> KeyPair {
    KeyPair::generate_for(algorithm).unwrap()
}

fn pki_with(intermediate: CertificateParams, leaf: CertificateParams, key: KeyPair) -> Pki {
    let (root_key, intermediate_key) = (
        self::key(&PKCS_ECDSA_P384_SHA384),
        self::key(&PKCS_ECDSA_P384_SHA384),
    );
    let root = ca("Root");
    let root_issuer = Issuer::from_params(&root, &root_key);
    let intermediate_issuer = Issuer::from_params(&intermediate, &intermediate_key);
    Pki {
        root: root.self_signed(&root_key).unwrap(),
        intermediate: intermediate
            .signed_by(&intermediate_key, &root_issuer)
            .unwrap(),
        leaf: leaf.signed_by(&key, &intermediate_issuer).unwrap(),
        key,
    }
}

fn pki(leaf: CertificateParams, key: KeyPair) -> Pki {
    pki_with(ca("Intermediate"), leaf, key)
}

fn good() -> Pki {
    pki(params("leaf", &SANS), key(&PKCS_ECDSA_P384_SHA384))
}

struct Directory(PathBuf);

impl Directory {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!("elisx-tls-{}-{number}", std::process::id()));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for Directory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Only the owner may read a key that a person keeps.
fn private(file: &std::path::Path) {
    #[cfg(unix)]
    fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
}

fn check_at(chain: &str, key: &str, root: &Pki, profile: &str, now: u64) -> Vec<Problem> {
    let directory = Directory::new();
    let (chain_file, key_file) = (directory.0.join("chain"), directory.0.join("key"));
    fs::write(&chain_file, chain).unwrap();
    fs::write(&key_file, key).unwrap();
    private(&key_file);
    let config = elisx_config::parse(&format!(
        "version = 1
        [[listener]]
        name = \"https\"
        address = \"0.0.0.0:443\"
        protocol = \"https\"
        tls_profile = \"{profile}\"
        [[certificate]]
        name = \"c\"
        chain = {chain_file:?}
        key = {key_file:?}
        [[site]]
        hosts = [{HOSTS}]
        listeners = [\"https\"]
        certificate = \"c\""
    ))
    .unwrap();
    let mut roots = RootCertStore::empty();
    roots.add(root.root.der().clone()).unwrap();
    check_certificates(&config, &roots, UNIX_EPOCH + Duration::from_secs(now)).1
}

fn check(pki: &Pki, profile: &str) -> Vec<Problem> {
    let chain = pki.leaf.pem() + &pki.intermediate.pem();
    check_at(&chain, &pki.key.serialize_pem(), pki, profile, NOW)
}

#[track_caller]
fn expect(found: &[Problem], severity: Severity, at: &str, message: &str) {
    assert!(
        found.len() == 1
            && found[0].severity == severity
            && found[0].at == at
            && found[0].message.contains(message),
        "expected one {severity:?} at {at} containing {message:?}, got {found:#?}"
    );
}

#[track_caller]
fn expect_error(found: &[Problem], message: &str) {
    expect(found, Severity::Error, "certificate[0].chain", message);
}

#[track_caller]
fn expect_warning(found: &[Problem], message: &str) {
    expect(found, Severity::Warning, "certificate[0].chain", message);
}

#[test]
fn valid_chain_has_no_problems() {
    assert_eq!(check(&good(), "strict"), []);
}

#[test]
fn missing_files_are_left_to_check_files() {
    let text = include_str!("../../../examples/reverse-proxy.toml");
    let config = elisx_config::parse(text).unwrap();
    let (_, found) = check_certificates(&config, &RootCertStore::empty(), SystemTime::now());
    assert_eq!(found, []);
}

#[test]
fn key_of_another_certificate() {
    let pki = Pki {
        key: key(&PKCS_ECDSA_P384_SHA384),
        ..good()
    };
    let found = check(&pki, "modern");
    expect(
        &found,
        Severity::Error,
        "certificate[0].key",
        "does not belong",
    );
}

#[test]
fn unreadable_contents() {
    let pki = good();
    let key = pki.key.serialize_pem();
    let chain = pki.leaf.pem() + &pki.intermediate.pem();
    expect_error(&check_at("", &key, &pki, "modern", NOW), "no PEM");
    let huge = "x".repeat(1 << 20) + &key;
    let found = check_at(&chain, &huge, &pki, "modern", NOW);
    expect(
        &found,
        Severity::Error,
        "certificate[0].key",
        "larger than 1 MiB",
    );
    let found = check_at(&chain, "nonsense", &pki, "modern", NOW);
    expect(
        &found,
        Severity::Error,
        "certificate[0].key",
        "cannot read a private key",
    );
}

#[test]
fn validity_period() {
    let mut leaf = params("leaf", &SANS);
    leaf.not_after = date_time_ymd(2026, 6, 1);
    let expired = pki(leaf, key(&PKCS_ECDSA_P384_SHA384));
    expect_error(&check(&expired, "modern"), "certificate 1 expired on");

    let mut leaf = params("leaf", &SANS);
    leaf.not_before = date_time_ymd(2026, 12, 1);
    let future = pki(leaf, key(&PKCS_ECDSA_P384_SHA384));
    expect_error(&check(&future, "modern"), "not valid before");

    let mut leaf = params("leaf", &SANS);
    leaf.not_after = date_time_ymd(2026, 7, 20);
    let soon = pki(leaf, key(&PKCS_ECDSA_P384_SHA384));
    expect_warning(&check(&soon, "modern"), "expires soon");

    let mut intermediate = ca("Intermediate");
    intermediate.not_after = date_time_ymd(2026, 6, 1);
    let key = key(&PKCS_ECDSA_P384_SHA384);
    let expired = pki_with(intermediate, params("leaf", &SANS), key);
    expect_error(&check(&expired, "modern"), "certificate 2 expired on");
}

#[test]
fn host_names_come_from_the_san() {
    let key = || key(&PKCS_ECDSA_P384_SHA384);
    let wrong = pki(params("example.com", &["example.com"]), key());
    expect_error(
        &check(&wrong, "modern"),
        "does not cover host \"*.example.com\"",
    );

    // Only the common name matches.
    let none = pki(params("example.com", &[]), key());
    let found = check(&none, "modern");
    assert_eq!(found.len(), 2, "{found:#?}");
    assert!(found[0].message.contains("no host names at all"));
}

#[test]
fn chain_order_and_content() {
    let pki = good();
    let key = pki.key.serialize_pem();
    let (leaf, intermediate, root) = (pki.leaf.pem(), pki.intermediate.pem(), pki.root.pem());
    let check = |chain: String| check_at(&chain, &key, &pki, "modern", NOW);

    assert_eq!(check(leaf.clone() + &intermediate + &root), []);
    let found = check(leaf.clone() + &root + &intermediate);
    assert!(found[0].message.contains("order must be"), "{found:#?}");
    expect_warning(&check(leaf), "intermediate certificates are missing");
}

#[test]
fn forged_issuer() {
    // Same names, other keys: only the signature reveals it.
    let (pki, other) = (good(), good());
    let chain = pki.leaf.pem() + &other.intermediate.pem();
    let found = check_at(&chain, &pki.key.serialize_pem(), &pki, "modern", NOW);
    expect_error(&found, "the chain is not valid");
}

#[test]
fn issuer_must_be_a_ca() {
    let key = key(&PKCS_ECDSA_P384_SHA384);
    let pki = pki_with(params("No CA", &[]), params("leaf", &SANS), key);
    expect_error(&check(&pki, "modern"), "not a CA certificate");
}

#[test]
fn unknown_root_is_a_warning() {
    let (pki, other) = (good(), good());
    let chain = pki.leaf.pem() + &pki.intermediate.pem();
    let found = check_at(&chain, &pki.key.serialize_pem(), &other, "modern", NOW);
    expect_warning(&found, "does not lead to a root trusted by this system");
}

#[test]
fn self_signed_is_a_warning() {
    let key = key(&PKCS_ECDSA_P384_SHA384);
    let leaf = params("leaf", &SANS).self_signed(&key).unwrap();
    let found = check_at(&leaf.pem(), &key.serialize_pem(), &good(), "modern", NOW);
    expect_warning(&found, "self-signed");
}

#[test]
fn key_types_per_profile() {
    let rsa = |size| KeyPair::generate_rsa_for(&PKCS_RSA_SHA256, size).unwrap();
    // Key, number of errors in strict, hybrid-p384, modern and compatibility.
    for (key, expected) in [
        (key(&PKCS_ECDSA_P384_SHA384), [0, 0, 0, 0]),
        (key(&PKCS_ECDSA_P256_SHA256), [1, 0, 0, 0]),
        (rsa(RsaKeySize::_3072), [1, 0, 0, 0]),
        (rsa(RsaKeySize::_2048), [1, 1, 1, 0]),
        (key(&PKCS_ML_DSA_65), [0, 0, 0, 0]),
        (key(&PKCS_ML_DSA_44), [1, 1, 1, 1]),
        (key(&PKCS_ED25519), [1, 1, 1, 1]),
    ] {
        let name = format!("{:?}", key.algorithm());
        let pki = pki(params("leaf", &SANS), key);
        let errors = ["strict", "hybrid-p384", "modern", "compatibility"].map(|profile| {
            let found = check(&pki, profile);
            let errors = found.iter().filter(|p| p.severity == Severity::Error);
            errors
                .inspect(|p| assert!(p.message.contains("not allowed by"), "{name}: {p}"))
                .count()
        });
        assert_eq!(errors, expected, "{name}");
    }
}

/// A configuration with an automatic certificate and one from files, both for example.com.
#[cfg(unix)]
struct Mixed {
    directory: Directory,
    config: elisx_config::Config,
    /// The only one that automatic certificates may come from.
    authority: (CertificateParams, KeyPair),
}

#[cfg(unix)]
impl Mixed {
    fn new() -> Self {
        let directory = Directory::new();
        let storage = &directory.0;
        let mut authority = ca("Root");
        authority.not_before = date_time_ymd(2000, 1, 1);
        authority.not_after = date_time_ymd(4000, 1, 1);
        let authority = (authority, key(&PKCS_ECDSA_P384_SHA384));
        let roots = storage.join("roots.pem");
        fs::write(&roots, authority.0.self_signed(&authority.1).unwrap().pem()).unwrap();
        let text = format!(
            "version = 1
            [acme]
            directory = \"https://ca.example/dir\"
            terms_of_service_agreed = true
            storage = {storage:?}
            roots = {roots:?}
            [[certificate]]
            name = \"automatic\"
            acme = true
            [[certificate]]
            name = \"files\"
            chain = {0:?}
            key = {0:?}
            [[site]]
            hosts = [\"example.com\"]
            listeners = []
            certificate = \"automatic\"
            [[site]]
            hosts = [\"example.com\"]
            listeners = []
            certificate = \"files\"",
            storage.join("files")
        );
        let config = elisx_config::parse(&text).unwrap();
        let mixed = Self {
            directory,
            config,
            authority,
        };
        fs::create_dir_all(mixed.automatic().parent().unwrap()).unwrap();
        mixed
    }

    fn automatic(&self) -> PathBuf {
        let acme = self.config.acme.as_ref().unwrap();
        acme.certificate_file("automatic").into()
    }

    /// Stores a certificate of the authority that ends in this year.
    fn write(&self, file: &std::path::Path, host: &str, end: i32) {
        use std::os::unix::fs::PermissionsExt;
        let key = key(&PKCS_ECDSA_P384_SHA384);
        let mut params = params("leaf", &[host]);
        params.not_before = date_time_ymd(2000, 1, 1);
        params.not_after = date_time_ymd(end, 1, 1);
        let issuer = Issuer::from_params(&self.authority.0, &self.authority.1);
        let pem = key.serialize_pem() + &params.signed_by(&key, &issuer).unwrap().pem();
        fs::write(file, pem).unwrap();
        fs::set_permissions(file, fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn load(&self) -> (elisx_tls::LoadedCertificates, Vec<Problem>) {
        check_certificates(&self.config, &RootCertStore::empty(), SystemTime::now())
    }
}

#[cfg(unix)]
#[test]
fn expired_automatic_certificate_is_known_but_not_used() {
    let mixed = Mixed::new();
    mixed.write(&mixed.automatic(), "example.com", 2020);
    let (loaded, problems) = mixed.load();
    assert!(loaded.get("automatic").is_some());
    assert!(loaded.usable("automatic").is_none());
    expect_warning(&problems, "HTTPS is refused for its hosts until");
}

/// Somebody exchanges both files while 3lisx runs.
#[cfg(unix)]
#[test]
fn renewal_takes_over_only_flawless_automatic_certificates() {
    let mixed = Mixed::new();
    let (automatic, files) = (mixed.automatic(), mixed.directory.0.join("files"));
    mixed.write(&automatic, "example.com", 4000);
    mixed.write(&files, "example.com", 4000);
    let (loaded, _) = mixed.load();
    let is_same = |other: &elisx_tls::LoadedCertificates, name: &str| {
        loaded.usable(name).unwrap().cert == other.usable(name).unwrap().cert
    };

    for (host, end) in [("example.com", 2020), ("example.org", 4000)] {
        mixed.write(&automatic, host, end);
        let (renewed, problems) = loaded.renewed(&mixed.config);
        assert!(is_same(&renewed, "automatic"), "{host} {end}");
        assert!(!problems.is_empty());
    }
    mixed.write(&automatic, "example.com", 4000);
    mixed.write(&files, "example.com", 4000);
    let (renewed, _) = loaded.renewed(&mixed.config);
    assert!(!is_same(&renewed, "automatic"));
    assert!(is_same(&renewed, "files"));
}
