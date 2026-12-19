use std::{fs, time::SystemTime};

use elisx_certs::Certificates;
use elisx_config::{Config, Problem};
use elisx_proxy::{CertificateInUse, Limits, Server, event};
use elisx_tls::{Checked, LoadedCertificates, examine};
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

use crate::history::{History, Origin, version_of};

/// The server, the configuration in force and the care for its certificates.
pub struct Service {
    path: String,
    config: Config,
    server: Server,
    /// In force, whatever their files contain in the meantime.
    loaded: LoadedCertificates,
    pub certificates: Certificates,
    /// Name of the configuration in force, as in the history.
    pub version: String,
    pub text: String,
    pub started: String,
}

/// Why a configuration was not activated.
pub struct Failure {
    pub message: String,
    pub problems: Vec<Problem>,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            message,
            problems: Vec::new(),
        }
    }
}

impl Service {
    /// Expects a configuration that passed all checks, and its text.
    pub fn start(path: &str, checked: Checked, text: &str) -> Result<Self, String> {
        let Checked {
            config,
            certificates: loaded,
        } = checked;
        Certificates::prepare(&config)?;
        let server = Server::start(&config, &loaded, Limits::default())?;
        let mut certificates = Certificates::default();
        certificates.manage(&config, server.challenges());
        log_addresses(&server);
        record(text, &Origin::default());
        Ok(Self {
            path: path.into(),
            config,
            server,
            loaded,
            certificates,
            version: version_of(text),
            text: text.into(),
            started: now()?,
        })
    }

    /// Activates the file that was given at the start.
    pub fn reload(&mut self) -> Result<Vec<Problem>, Failure> {
        self.reopen_logs();
        let text =
            fs::read_to_string(&self.path).map_err(|e| format!("cannot read {}: {e}", self.path));
        let result = match text {
            Ok(text) => self.try_to_activate(&text, &Origin::default()),
            Err(message) => Err(message.into()),
        };
        self.log("reloaded", "reload failed, nothing changed", result)
    }

    /// Activates a configuration without its file. After a restart, the file counts
    /// again. Returns warnings.
    pub fn activate(&mut self, text: &str, origin: &Origin) -> Result<Vec<Problem>, Failure> {
        let result = self.try_to_activate(text, origin);
        self.log("activated", "activation failed, nothing changed", result)
    }

    /// Keeps the configuration in force, even if its file has changed since: only a
    /// person decides when changes are activated.
    pub fn use_new_certificates(&mut self) {
        let (renewed, problems) = self.loaded.renewed(&self.config);
        for problem in &problems {
            eprintln!("{problem}");
        }
        match self.server.activate(&self.config, &renewed) {
            Ok(()) => {
                self.loaded = renewed;
                event("certificates activated", "existing connections continue");
            }
            Err(message) => {
                event("certificates not activated, trying again", message);
                self.certificates.remind();
            }
        }
    }

    pub fn reopen_logs(&self) {
        self.server.reopen_logs();
    }

    pub fn clear_cache(&self) {
        self.server.clear_cache();
        event("cache cleared", "answers are asked from the backends again");
    }

    pub fn certificates_in_use(&self) -> Vec<CertificateInUse> {
        self.server.certificates()
    }

    pub async fn stop(self) {
        self.server.stop().await;
    }

    fn try_to_activate(&mut self, text: &str, origin: &Origin) -> Result<Vec<Problem>, Failure> {
        let (checked, problems) = examine(text, true);
        for problem in &problems {
            eprintln!("{problem}");
        }
        let Some(checked) = checked else {
            let message = "the configuration has errors".into();
            return Err(Failure { message, problems });
        };
        let Checked {
            config,
            certificates,
        } = checked;
        Certificates::prepare(&config)?;
        self.server.activate(&config, &certificates)?;
        self.certificates.manage(&config, self.server.challenges());
        self.config = config;
        self.loaded = certificates;
        self.version = version_of(text);
        self.text = text.into();
        record(text, origin);
        Ok(problems)
    }

    fn log(
        &self,
        success: &str,
        failure: &str,
        result: Result<Vec<Problem>, Failure>,
    ) -> Result<Vec<Problem>, Failure> {
        match &result {
            Ok(_) => {
                event(success, &self.version);
                log_addresses(&self.server);
            }
            Err(reason) => event(failure, &reason.message),
        }
        result
    }
}

/// Not a reason to stop: the configuration is in force and works.
fn record(text: &str, origin: &Origin) {
    if let Err(message) = History::open().record(text, origin) {
        event("configuration not kept", message);
    }
}

fn log_addresses(server: &Server) {
    for address in server.addresses().unwrap_or_default() {
        event("listening", address);
    }
}

pub fn now() -> Result<String, String> {
    to_text(SystemTime::now())
}

/// In UTC, to the second.
pub fn to_text(time: SystemTime) -> Result<String, String> {
    let time = OffsetDateTime::from(time).replace_nanosecond(0);
    time.map_err(|e| e.to_string())?
        .format(&Rfc3339)
        .map_err(|e| e.to_string())
}
