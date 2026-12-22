use std::{
    net::IpAddr,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use elisx_config::RequestLimit;
use tokio::{
    sync::{OwnedSemaphorePermit, Semaphore},
    time::Instant,
};

use crate::{
    clients::{Admission, Clients, TooMany},
    limits::Limit,
    log::event,
    metrics::Metrics,
    throttle::Throttle,
};

/// An attack must not fill the log.
const PAUSE_BETWEEN_REPORTS: Duration = Duration::from_secs(60);

/// Browsers open several connections at once, also for several sites.
const HANDSHAKES_AT_ONCE: u32 = 5;

/// Decides which connections are served, for all listeners together, and counts requests.
pub struct Gate {
    pub requests: Clients,
    slots: Arc<Semaphore>,
    connections: Clients,
    handshakes: Mutex<Option<(u32, Arc<Throttle>)>>,
    last_report: Mutex<Option<Instant>>,
    metrics: Metrics,
}

impl Gate {
    pub fn new(connections: usize, clients: Clients, metrics: Metrics) -> Self {
        Self {
            requests: Clients::default(),
            slots: Arc::new(Semaphore::new(connections)),
            connections: clients,
            handshakes: Mutex::default(),
            last_report: Mutex::default(),
            metrics,
        }
    }

    pub fn set_limits(&self, limits: &elisx_config::Limits) {
        self.requests
            .set_limits(limits.requests, limits.requests_per_client);
        // Further ones wait for a slot.
        self.connections
            .set_limits(usize::MAX, limits.connections_per_client);
        let rate = limits.handshakes_per_client;
        let mut handshakes = lock(&self.handshakes);
        if handshakes.as_ref().is_none_or(|(known, _)| *known != rate) {
            let limit = RequestLimit {
                requests_per_second: rate,
                burst: rate.saturating_mul(HANDSHAKES_AT_ONCE),
            };
            let throttle = Throttle::new(&limit, 1);
            *handshakes = Some((rate, Arc::new(throttle)));
        }
    }

    /// Waits until another connection is possible. New ones wait in the system until then.
    pub async fn free_slot(&self) -> Option<OwnedSemaphorePermit> {
        self.slots.clone().acquire_owned().await.ok()
    }

    /// `None` if the client has to go, before TLS costs anything.
    pub fn admit(&self, address: IpAddr, uses_tls: bool) -> Option<Admission> {
        let connection = match self.connections.admit(address) {
            Ok(connection) => connection,
            Err(TooMany::OfClient(count)) => {
                self.metrics.connection_refused();
                self.report("connections refused", || {
                    format!("{address} already has {count}, see connections_per_client")
                });
                return None;
            }
            Err(TooMany::OfAll) => return None,
        };
        if uses_tls && !self.may_start_handshake(address) {
            self.metrics.limited(Limit::Handshakes);
            self.report("handshakes refused", || {
                format!("{address} starts too many, see handshakes_per_client")
            });
            return None;
        }
        Some(connection)
    }

    fn may_start_handshake(&self, address: IpAddr) -> bool {
        let throttle = lock(&self.handshakes)
            .as_ref()
            .map(|(_, throttle)| throttle.clone());
        throttle.is_none_or(|throttle| throttle.admit(address))
    }

    fn report(&self, name: &str, detail: impl FnOnce() -> String) {
        let now = Instant::now();
        let mut last = lock(&self.last_report);
        if last.is_none_or(|last| now >= last + PAUSE_BETWEEN_REPORTS) {
            *last = Some(now);
            event(name, detail());
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
