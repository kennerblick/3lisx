use std::{
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
};

use elisx_proxy::Limits;
use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P384_SHA384, date_time_ymd};
use tokio::process::Command;

use super::Proxy;

/// 3lisx with HTTPS for `a.example` and `b.example`.
pub struct Https {
    pub proxy: Proxy,
    pub directory: PathBuf,
    pub config: String,
}

impl Https {
    /// Both sites have their own certificate, stored under their name.
    pub fn start(backend: SocketAddr, limits: Limits) -> Self {
        let port = backend.port();
        let directory = std::env::temp_dir().join(format!("elisx-https-{port}"));
        fs::create_dir(&directory).unwrap();
        let mut config = format!(
            r#"
            version = 1
            [[listener]]
            name = "https"
            address = "127.0.0.1:0"
            protocol = "https"
            [[upstream]]
            name = "app"
            servers = ["http://{}"]
            "#,
            backend
        );
        for host in ["a.example", "b.example"] {
            let (chain, key) = create_certificate(&directory, host);
            config += &format!(
                r#"
                [[certificate]]
                name = "{host}"
                chain = {chain:?}
                key = {key:?}
                [[site]]
                hosts = ["{host}"]
                listeners = ["https"]
                certificate = "{host}"
                [[site.route]]
                path = "/"
                upstream = "app"
                "#
            );
        }
        Self {
            proxy: Proxy::start(&config, limits),
            directory,
            config,
        }
    }

    /// Returns curl's success and its output: body, HTTP version and status.
    pub async fn curl(&self, host: &str, trusted: &str, options: &[&str]) -> (bool, String) {
        let port = self.proxy.addresses[0].port();
        let output = Command::new("curl")
            .args(["--silent", "--max-time", "20"])
            .args(["--write-out", "HTTP/%{http_version} %{http_code}"])
            .args(["--resolve", &format!("{host}:{port}:127.0.0.1")])
            .arg("--cacert")
            .arg(self.directory.join(trusted))
            .args(options)
            .arg(format!("https://{host}:{port}/path"))
            .output()
            .await
            .unwrap();
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        (output.status.success(), text)
    }
}

/// Replaces existing files.
pub fn create_certificate(directory: &Path, host: &str) -> (PathBuf, PathBuf) {
    write_certificate(directory, host, |_| {})
}

pub fn create_expired_certificate(directory: &Path, host: &str) {
    write_certificate(directory, host, |params| {
        params.not_after = date_time_ymd(2020, 1, 1);
    });
}

fn write_certificate(
    directory: &Path,
    host: &str,
    change: impl FnOnce(&mut CertificateParams),
) -> (PathBuf, PathBuf) {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
    let mut params = CertificateParams::new(vec![host.into()]).unwrap();
    change(&mut params);
    let certificate = params.self_signed(&key).unwrap();
    let (chain_file, key_file) = (
        directory.join(host),
        directory.join(format!("{host}.private")),
    );
    fs::write(&chain_file, certificate.pem()).unwrap();
    fs::write(&key_file, key.serialize_pem()).unwrap();
    #[cfg(unix)]
    fs::set_permissions(
        &key_file,
        std::os::unix::fs::PermissionsExt::from_mode(0o600),
    )
    .unwrap();
    (chain_file, key_file)
}

impl Drop for Https {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}
