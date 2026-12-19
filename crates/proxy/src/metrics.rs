use std::{
    fmt,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use prometheus_client::{
    encoding::{EncodeLabelSet, text::encode},
    metrics::{counter::Counter, family::Family, gauge::Gauge, histogram::Histogram},
    registry::{Registry, Unit},
};

use crate::{
    backend::Upstream,
    clients::Clients,
    limits::Limit,
    log::{Tls, lost_lines},
};

const DURATIONS: [f64; 13] = [
    0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0, 60.0,
];

/// Figures for monitoring. They continue over a change of the configuration.
/// Labels only contain names from the configuration: clients must not be able to
/// create new ones.
#[derive(Clone)]
pub struct Metrics(Arc<Inner>);

struct Inner {
    registry: Registry,
    clients: Clients,
    configured: Mutex<Configured>,
    requests: Family<RequestLabels, Counter>,
    duration: Family<SiteLabels, Histogram>,
    sent: Family<SiteLabels, Counter>,
    cache: Family<CacheLabels, Counter>,
    connections: Gauge,
    connections_refused: Counter,
    limited: Family<LimitLabels, Counter>,
    handshakes: Family<Tls, Counter>,
    backends: Family<BackendLabels, Gauge>,
    certificates: Family<CertificateLabels, Gauge>,
}

/// What is looked at when somebody asks for the figures.
#[derive(Default)]
pub struct Configured {
    pub public: bool,
    pub upstreams: Vec<Arc<Upstream>>,
    pub certificates: Vec<CertificateInUse>,
}

/// Only what people need to know about its validity.
#[derive(Clone)]
pub struct CertificateInUse {
    pub name: String,
    pub valid_from: SystemTime,
    pub expires: SystemTime,
}

/// A finished request. Names are empty if the request did not get that far.
pub struct Finished<'a> {
    pub listener: &'a str,
    pub site: &'a str,
    pub upstream: &'a str,
    pub status: Option<u16>,
    pub cache: Option<&'a str>,
    pub bytes: u64,
    pub duration: Duration,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct RequestLabels {
    listener: String,
    site: String,
    upstream: String,
    status: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct SiteLabels {
    listener: String,
    site: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct CacheLabels {
    listener: String,
    site: String,
    result: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct LimitLabels {
    limit: &'static str,
}

impl LimitLabels {
    fn of(limit: Limit) -> Self {
        Self {
            limit: limit.name(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct BackendLabels {
    upstream: String,
    server: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, EncodeLabelSet)]
struct CertificateLabels {
    certificate: String,
}

impl Metrics {
    pub fn new(clients: Clients) -> Self {
        let mut inner = Inner {
            registry: Registry::with_prefix("elisx"),
            configured: Mutex::default(),
            requests: Family::default(),
            duration: Family::new_with_constructor(|| Histogram::new(DURATIONS)),
            sent: Family::default(),
            cache: Family::default(),
            connections: Gauge::default(),
            connections_refused: Counter::default(),
            limited: Family::default(),
            handshakes: Family::default(),
            backends: Family::default(),
            certificates: Family::default(),
            clients,
        };
        let registry = &mut inner.registry;
        registry.register("requests", "Finished requests", inner.requests.clone());
        registry.register_with_unit(
            "request_duration",
            "Time from the request to the end of the response",
            Unit::Seconds,
            inner.duration.clone(),
        );
        registry.register_with_unit(
            "response_body",
            "Size of sent response bodies",
            Unit::Bytes,
            inner.sent.clone(),
        );
        registry.register(
            "cache_lookups",
            "Requests that the cache answered (hit) or not (miss)",
            inner.cache.clone(),
        );
        registry.register("connections", "Open connections", inner.connections.clone());
        registry.register(
            "connections_refused",
            "Connections of clients that had too many",
            inner.connections_refused.clone(),
        );
        for limit in Limit::ALL {
            let _ = inner.limited.get_or_create(&LimitLabels::of(limit));
        }
        registry.register(
            "limited",
            "Requests and connections that a limit has ended",
            inner.limited.clone(),
        );
        registry.register(
            "tls_handshakes",
            "Finished TLS handshakes by version and group of the key exchange",
            inner.handshakes.clone(),
        );
        registry.register(
            "log_lines_lost",
            "Lines that could not be written or had to wait too long",
            lost_lines(),
        );
        registry.register(
            "backend_up",
            "Whether a backend server is used (1) or skipped (0)",
            inner.backends.clone(),
        );
        registry.register_with_unit(
            "certificate_expiry_timestamp",
            "End of validity, in Unix time",
            Unit::Seconds,
            inner.certificates.clone(),
        );
        Self(Arc::new(inner))
    }

    pub fn set_configured(&self, configured: Configured) {
        let current = self.0.configured.lock();
        *current.unwrap_or_else(PoisonError::into_inner) = configured;
    }

    pub fn certificates(&self) -> Vec<CertificateInUse> {
        let current = self.0.configured.lock();
        let current = current.unwrap_or_else(PoisonError::into_inner);
        current.certificates.clone()
    }

    pub fn connection_refused(&self) {
        self.0.connections_refused.inc();
    }

    pub fn handshake(&self, tls: Tls) {
        self.0.handshakes.get_or_create(&tls).inc();
    }

    pub fn limited(&self, limit: Limit) {
        self.0.limited.get_or_create(&LimitLabels::of(limit)).inc();
    }

    pub fn count(&self, request: &Finished) {
        let status = match request.status {
            Some(status) => format!("{}xx", status / 100),
            None => "none".into(),
        };
        let site = SiteLabels {
            listener: request.listener.into(),
            site: request.site.into(),
        };
        self.0
            .duration
            .get_or_create(&site)
            .observe(request.duration.as_secs_f64());
        self.0.sent.get_or_create(&site).inc_by(request.bytes);
        if let Some(result) = request.cache {
            let labels = CacheLabels {
                listener: site.listener.clone(),
                site: site.site.clone(),
                result: result.into(),
            };
            self.0.cache.get_or_create(&labels).inc();
        }
        let labels = RequestLabels {
            listener: site.listener,
            site: site.site,
            upstream: request.upstream.into(),
            status,
        };
        self.0.requests.get_or_create(&labels).inc();
    }

    /// The figures in the format of Prometheus. `None` if they are not public.
    pub fn text(&self) -> Option<Result<String, fmt::Error>> {
        let inner = &self.0;
        let configured = inner.configured.lock();
        let configured = configured.unwrap_or_else(PoisonError::into_inner);
        if !configured.public {
            return None;
        }
        inner.connections.set(number(inner.clients.open()));
        inner.backends.clear();
        for upstream in &configured.upstreams {
            for server in upstream.servers() {
                let labels = BackendLabels {
                    upstream: upstream.name().into(),
                    server: server.name.clone(),
                };
                let gauge = inner.backends.get_or_create(&labels);
                gauge.set(i64::from(server.works()));
            }
        }
        inner.certificates.clear();
        for certificate in &configured.certificates {
            let labels = CertificateLabels {
                certificate: certificate.name.clone(),
            };
            let expires = certificate.expires.duration_since(UNIX_EPOCH);
            let seconds = expires.unwrap_or_default().as_secs();
            let gauge = inner.certificates.get_or_create(&labels);
            gauge.set(number(seconds));
        }
        let mut text = String::new();
        Some(encode(&mut text, &inner.registry).map(|()| text))
    }
}

fn number(value: impl TryInto<i64>) -> i64 {
    value.try_into().unwrap_or(i64::MAX)
}
