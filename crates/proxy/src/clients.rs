use std::{
    collections::HashMap,
    net::{IpAddr, Ipv6Addr},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

/// Counts what every client has open, connections or requests, so that a single one cannot
/// use up everything.
#[derive(Clone, Default)]
pub struct Clients(Arc<Mutex<State>>);

#[derive(Default)]
struct State {
    most: usize,
    most_per_client: usize,
    total: usize,
    open: HashMap<IpAddr, usize>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum TooMany {
    /// The client already has this many.
    OfClient(usize),
    OfAll,
}

impl Clients {
    /// What is open already continues, even if it is more than that.
    pub fn set_limits(&self, most: usize, most_per_client: usize) {
        let mut state = self.lock();
        state.most = most;
        state.most_per_client = most_per_client;
    }

    pub fn open(&self) -> usize {
        self.lock().total
    }

    /// Counts one more until the returned value is dropped.
    pub fn admit(&self, address: IpAddr) -> Result<Admission, TooMany> {
        let client = client(address);
        let mut state = self.lock();
        let count = state.open.get(&client).copied().unwrap_or_default();
        if count >= state.most_per_client {
            return Err(TooMany::OfClient(count));
        }
        if state.total >= state.most {
            return Err(TooMany::OfAll);
        }
        state.open.insert(client, count + 1);
        state.total += 1;
        Ok(Admission {
            clients: self.clone(),
            client,
        })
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
        state.total -= 1;
        if let Some(count) = state.open.get_mut(&self.client) {
            *count -= 1;
            if *count == 0 {
                state.open.remove(&self.client);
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

    fn clients(most: usize, most_per_client: usize) -> Clients {
        let clients = Clients::default();
        clients.set_limits(most, most_per_client);
        clients
    }

    fn admit(clients: &Clients, address: &str) -> Result<Admission, TooMany> {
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
            let clients = clients(9, 1);
            let _first = admit(&clients, first).ok().unwrap();
            assert_eq!(admit(&clients, second).is_err(), same, "{second}");
        }
    }

    #[test]
    fn nothing_is_kept_about_clients_that_left() {
        let clients = clients(3, 2);
        let open = [(); 2].map(|()| admit(&clients, "192.0.2.1").ok().unwrap());
        let refused = admit(&clients, "192.0.2.1").err().unwrap();
        assert_eq!(refused, TooMany::OfClient(2));
        let _other = admit(&clients, "192.0.2.2").ok().unwrap();
        let refused = admit(&clients, "192.0.2.3").err().unwrap();
        assert_eq!(refused, TooMany::OfAll);
        drop(open);
        assert_eq!(clients.open(), 1);
        assert_eq!(clients.lock().open.len(), 1);
        assert!(admit(&clients, "192.0.2.1").is_ok());
    }
}
