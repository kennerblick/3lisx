use std::{
    fs,
    io::{BufRead, BufReader},
    net::TcpListener,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicU16, Ordering},
        mpsc::{Receiver, channel},
    },
    thread::spawn,
    time::{Duration, Instant},
};

use rcgen::{CertificateParams, KeyPair, PKCS_ECDSA_P384_SHA384};
use serde_json::Value;

/// Longer than 3lisx waits for a certificate authority.
const PATIENCE: Duration = Duration::from_secs(120);

/// A running 3lisx with its own directory. It trusts the certificate in the file
/// `localhost` there.
pub struct Running {
    pub process: Child,
    /// Ends with the process.
    pub log: Receiver<String>,
    pub directory: PathBuf,
}

impl Running {
    /// `config` gets the directory and returns the configuration.
    pub fn start(name: &str, config: impl FnOnce(&Path) -> String) -> Self {
        let directory = std::env::temp_dir().join(format!("elisx-{name}-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        fs::write(directory.join("config.toml"), config(&directory)).unwrap();
        let mut process = Command::new(crate::program())
            .arg("run")
            .arg(directory.join("config.toml"))
            .env("SSL_CERT_FILE", directory.join("localhost"))
            .env("STATE_DIRECTORY", &directory)
            .env("RUNTIME_DIRECTORY", &directory)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        let (sender, log) = channel();
        spawn(move || {
            let lines = output.lines().map_while(Result::ok);
            lines.map(|line| sender.send(line)).all(|sent| sent.is_ok())
        });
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
        self.wait_for_line(event);
    }

    /// Returns the line of the event.
    pub fn wait_for_line(&mut self, event: &str) -> String {
        let end = Instant::now() + PATIENCE;
        let mut seen = Vec::new();
        let mut found = None;
        while found.is_none()
            && let Ok(line) = self.log.recv_timeout(end - Instant::now().min(end))
        {
            match parse(&line)["event"] == event {
                true => found = Some(line),
                false => seen.push(line),
            }
        }
        assert!(found.is_some(), "no {event:?}, but\n{}", seen.join("\n"));
        found.unwrap_or_default()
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

pub fn parse(line: &str) -> Value {
    serde_json::from_str(line).unwrap()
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
