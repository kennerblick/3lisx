use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use prometheus_client::metrics::counter::Counter;
use tokio::time::Instant;

use crate::log::event;

/// An attack must not fill the log.
const PAUSE_BETWEEN_REPORTS: Duration = Duration::from_secs(60);

/// Counts the connections of every client on all listeners together, so that a
/// single one cannot use them all.
#[derive(Clone, Default)]
pub struct Clients(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    limit: usize,
    connections: HashMap<IpAddr, usize>,
    last_report: Option<Instant>,
    refused: Counter,
}

impl Clients {
    /// Existing connections continue, even if there are more than that.
    pub fn set_limit(&self, limit: usize) {
        self.lock().limit = limit;
    }

    pub fn open(&self) -> usize {
        self.lock().connections.values().sum()
    }

    pub fn refused(&self) -> Counter {
        self.lock().refused.clone()
    }

    /// Counts a new connection until the returned value is dropped. `None` if the
    /// client has too many.
    pub fn admit(&self, address: IpAddr) -> Option<Admission> {
        let client = client(address);
        let mut state = self.lock();
        let count = state.connections.get(&client).copied().unwrap_or_default();
        if count < state.limit {
            state.connections.insert(client, count + 1);
            return Some(Admission {
                clients: self.clone(),
                client,
            });
        }
        state.refused.inc();
        let now = Instant::now();
        let report = state
            .last_report
            .is_none_or(|last| now >= last + PAUSE_BETWEEN_REPORTS);
        if report {
            state.last_report = Some(now);
        }
        drop(state);
        if report {
            event(
                "connections refused",
                format!("{address} already has {count}, see connections_per_client"),
            );
        }
        None
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub struct Admission {
    clients: Clients,
    client: IpAddr,
}

impl Drop for Admission {
    fn drop(&mut self) {
        let mut state = self.clients.lock();
        if let Some(count) = state.connections.get_mut(&self.client) {
            *count -= 1;
            if *count == 0 {
                state.connections.remove(&self.client);
            }
        }
    }
}

/// With IPv6, a single customer usually gets a whole /64 network.
pub fn client(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(address) => {
            let network = address.to_bits() & (u128::MAX << 64);
            Ipv6Addr::from_bits(network).into()
        }
        address => address,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn clients(limit: usize) -> Clients {
        let clients = Clients::default();
        clients.set_limit(limit);
        clients
    }

    fn admit(clients: &Clients, address: &str) -> Option<Admission> {
        clients.admit(address.parse().unwrap())
    }

    #[test]
    fn addresses_of_one_client_are_counted_together() {
        for (first, second, same) in [
            ("192.0.2.1", "192.0.2.1", true),
            ("192.0.2.1", "::ffff:192.0.2.1", true),
            ("192.0.2.1", "192.0.2.2", false),
            ("2001:db8::1", "2001:db8::ffff:0:0:1", true),
            ("2001:db8::1", "2001:db8:0:1::1", false),
        ] {
            let clients = clients(1);
            let _first = admit(&clients, first).unwrap();
            assert_eq!(admit(&clients, second).is_none(), same, "{second}");
        }
    }

    #[test]
    fn nothing_is_kept_about_clients_that_left() {
        let clients = clients(2);
        let connections = [(); 2].map(|()| admit(&clients, "192.0.2.1").unwrap());
        assert!(admit(&clients, "192.0.2.1").is_none());
        drop(connections);
        assert!(clients.lock().connections.is_empty());
        assert!(admit(&clients, "192.0.2.1").is_some());
    }
}
