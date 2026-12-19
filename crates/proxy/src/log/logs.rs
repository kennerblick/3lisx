use std::{io, net::IpAddr, path::Path};

use elisx_config::{HostMap, LogFormat};
use prometheus_client::encoding::EncodeLabelSet;
use serde::Serialize;
use time::OffsetDateTime;
use tokio_rustls::rustls;

use super::{
    Record, format, now,
    writer::{STDOUT, Writer},
};

/// Everywhere that requests are logged (ADR-0037).
pub struct Logs(Vec<Log>);

struct Log {
    settings: elisx_config::Log,
    /// `None` for all.
    hosts: Option<HostMap<()>>,
    writer: Writer,
}

/// What the client and 3lisx agreed on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, EncodeLabelSet)]
pub struct Tls {
    #[serde(rename = "tls")]
    version: &'static str,
    /// For the key exchange.
    group: &'static str,
}

impl Tls {
    pub fn of(session: &rustls::ServerConnection) -> Self {
        let version = session.protocol_version().and_then(|v| v.as_str());
        let group = session.negotiated_key_exchange_group();
        let group = group.and_then(|group| group.name().as_str());
        Self {
            version: version.unwrap_or("unknown"),
            group: group.unwrap_or("unknown"),
        }
    }
}

pub enum HandshakeFailure {
    /// The client left or was too slow, as browsers do with connections in reserve.
    Incomplete(String),
    /// The client does not speak TLS, or not as 3lisx does.
    Refused(String),
}

impl From<&io::Error> for HandshakeFailure {
    fn from(error: &io::Error) -> Self {
        let inner = error.get_ref();
        match inner.and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
            Some(error) => Self::Refused(error.to_string()),
            None => Self::Incomplete(error.to_string()),
        }
    }
}

impl Default for Logs {
    fn default() -> Self {
        Self(vec![Log {
            settings: elisx_config::Log {
                format: LogFormat::Json,
                file: None,
                hosts: Vec::new(),
            },
            hosts: None,
            writer: STDOUT.clone(),
        }])
    }
}

impl Logs {
    /// Files that are already open stay open.
    pub fn open(settings: &[elisx_config::Log], old: &Self) -> Result<Self, String> {
        if settings.is_empty() {
            return Ok(Self::default());
        }
        let open = |settings: &elisx_config::Log| {
            let mut known = old.0.iter();
            let writer = match &settings.file {
                None => STDOUT.clone(),
                file => match known.find(|log| log.settings.file == *file) {
                    Some(known) => known.writer.clone(),
                    None => Writer::to_file(Path::new(file.as_deref().unwrap_or_default()))?,
                },
            };
            let hosts = settings.hosts.iter().map(|host| (host.clone(), ()));
            Ok(Log {
                settings: settings.clone(),
                hosts: (!settings.hosts.is_empty()).then(|| hosts.collect()),
                writer,
            })
        };
        settings
            .iter()
            .map(open)
            .collect::<Result<_, _>>()
            .map(Self)
    }

    pub fn request(&self, record: &Record) {
        for log in self.0.iter().filter(|log| log.concerns(record)) {
            let line = match log.settings.format {
                LogFormat::Json => serde_json::to_string(record).ok(),
                LogFormat::Combined => Some(format::combined(record, local_now())),
                LogFormat::Errors => record
                    .is_limited()
                    .then(|| format::limited(record, local_now())),
            };
            if let Some(line) = line {
                log.writer.write(line.into());
            }
        }
    }

    /// Belongs to no host, so only logs for everything get it.
    pub fn handshake_failed(&self, listener: &str, client: IpAddr, failure: &HandshakeFailure) {
        let client = client.to_canonical();
        let (reason, is_refused) = match failure {
            HandshakeFailure::Incomplete(reason) => (reason, false),
            HandshakeFailure::Refused(reason) => (reason, true),
        };
        for log in self.0.iter().filter(|log| log.hosts.is_none()) {
            let line = match log.settings.format {
                LogFormat::Json => serde_json::json!({
                    "time": now(),
                    "event": "tls handshake failed",
                    "client": client,
                    "listener": listener,
                    "detail": reason,
                })
                .to_string(),
                LogFormat::Errors if is_refused => {
                    format::handshake_failed(reason, client, local_now())
                }
                LogFormat::Errors | LogFormat::Combined => continue,
            };
            log.writer.write(line.into());
        }
    }

    pub fn reopen(&self) {
        self.0.iter().for_each(|log| log.writer.reopen());
    }

    pub fn flush(&self) {
        self.0.iter().for_each(|log| log.writer.flush());
    }
}

impl Log {
    fn concerns(&self, record: &Record) -> bool {
        let host = || record.host.as_deref().unwrap_or_default();
        self.hosts
            .as_ref()
            .is_none_or(|hosts| hosts.get(host()).is_some())
    }
}

/// Other programs expect the time of the system in these formats.
fn local_now() -> OffsetDateTime {
    OffsetDateTime::now_local().unwrap_or_else(|_| OffsetDateTime::now_utc())
}
