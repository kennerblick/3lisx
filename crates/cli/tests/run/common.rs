use std::{
    fs,
    io::{self, BufRead, BufReader, Lines},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, ChildStdout, Command, Stdio},
    sync::atomic::{AtomicU16, Ordering},
};

use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P384_SHA384};
use serde_json::Value;

/// A running 3lisx with its own directory. It trusts the certificate in the file
/// `localhost` there.
pub struct Running {
    pub process: Child,
    pub log: Lines<BufReader<ChildStdout>>,
    pub directory: PathBuf,
}

impl Running {
    /// `config` gets the directory and returns the configuration.
    pub fn start(name: &str, config: impl FnOnce(&Path) -> String) -> Self {
        let directory = std::env::temp_dir().join(format!("elisx-{name}-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("config.toml"), config(&directory)).unwrap();
        let mut process = Command::new(env!("CARGO_BIN_EXE_3lisx"))
            .arg("run")
            .arg(directory.join("config.toml"))
            .env("SSL_CERT_FILE", directory.join("localhost"))
            .env("STATE_DIRECTORY", &directory)
            .env("RUNTIME_DIRECTORY", &directory)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let log = BufReader::new(process.stdout.take().unwrap()).lines();
        let mut server = Self {
            process,
            log,
            directory,
        };
        server.wait_for("listening");
        server.wait_for("listening");
        server
    }

    pub fn wait_for(&mut self, event: &str) {
        let mut entries = self.log.by_ref().map(parse);
        assert!(entries.any(|entry| entry["event"] == event), "{event}");
    }

    pub fn signal(&self, name: &str) {
        let process = self.process.id().to_string();
        let status = Command::new("kill").args(["-s", name, &process]).status();
        assert!(status.unwrap().success());
    }

    pub fn change_config(&self, from: &str, to: &str) {
        let path = self.directory.join("config.toml");
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains(from));
        fs::write(path, text.replace(from, to)).unwrap();
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
        let _ = fs::remove_dir_all(&self.directory);
    }
}

pub fn parse(line: io::Result<String>) -> Value {
    serde_json::from_str(&line.unwrap()).unwrap()
}

/// Never returns a port twice. Linux uses higher ones for outgoing connections, which
/// could occupy a port before the test does.
pub fn free_port() -> u16 {
    static NEXT: AtomicU16 = AtomicU16::new(20_000);
    loop {
        let port = NEXT.fetch_add(1, Ordering::Relaxed);
        if TcpListener::bind(("127.0.0.1", port)).is_ok() {
            return port;
        }
    }
}

/// Writes a self-signed certificate and its key to files.
pub fn create_certificate(directory: &Path, host: &str) -> (PathBuf, PathBuf) {
    let key = KeyPair::generate_for(&PKCS_ECDSA_P384_SHA384).unwrap();
    let params = CertificateParams::new(vec![host.into()]).unwrap();
    let certificate = params.self_signed(&key).unwrap();
    let chain_file = directory.join(host);
    let key_file = directory.join(format!("{host}.private"));
    fs::write(&chain_file, certificate.pem()).unwrap();
    fs::write(&key_file, key.serialize_pem()).unwrap();
    let chmod = Command::new("chmod").arg("600").arg(&key_file).status();
    assert!(chmod.unwrap().success());
    (chain_file, key_file)
}
