use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use elisx_config::RequestLimit;

use crate::clients::client;

pub const TOO_MANY_REQUESTS: &str = "too many requests from this client";
const SMALL: usize = 1024;

/// Limits the requests of every client to one site.
///
/// Each client has a supply of `burst` requests that refills at a steady rate. Only
/// the time when it is full again has to be known.
pub struct Throttle {
    refill_one: Duration,
    refill_all: Duration,
    supplies: Mutex<Supplies>,
}

struct Supplies {
    full_at: HashMap<IpAddr, Instant>,
    clean_up_at: usize,
}

impl Throttle {
    pub fn new(limit: &RequestLimit) -> Self {
        let refill_one = Duration::from_secs(1) / limit.requests_per_second.max(1);
        Self {
            refill_one,
            refill_all: refill_one * limit.burst,
            supplies: Mutex::new(Supplies {
                full_at: HashMap::new(),
                clean_up_at: SMALL,
            }),
        }
    }

    /// Whether the client may send another request now. Refused ones do not count.
    pub fn admit(&self, address: IpAddr) -> bool {
        self.admit_at(address, Instant::now())
    }

    fn admit_at(&self, address: IpAddr, now: Instant) -> bool {
        let client = client(address);
        let mut supplies = self.supplies.lock().unwrap_or_else(PoisonError::into_inner);
        let before = supplies.full_at.get(&client).copied();
        let full_at = before.unwrap_or(now).max(now) + self.refill_one;
        if full_at > now + self.refill_all {
            return false;
        }
        supplies.full_at.insert(client, full_at);
        supplies.clean_up(now);
        true
    }
}

impl Supplies {
    /// Forgets clients with a full supply, but not on every request, because it
    /// takes longer the more clients there are.
    fn clean_up(&mut self, now: Instant) {
        if self.full_at.len() >= self.clean_up_at {
            self.full_at.retain(|_, full_at| *full_at > now);
            self.clean_up_at = SMALL.max(self.full_at.len() * 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    const CLIENT: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));

    fn throttle(requests_per_second: u32, burst: u32) -> Throttle {
        Throttle::new(&RequestLimit {
            requests_per_second,
            burst,
        })
    }

    fn admitted(throttle: &Throttle, now: Instant) -> usize {
        (0..100).filter(|_| throttle.admit_at(CLIENT, now)).count()
    }

    #[test]
    fn supply_is_used_up_and_refills() {
        let throttle = throttle(10, 5);
        let start = Instant::now();
        for (after, expected) in [(0, 5), (99, 0), (100, 1), (400, 3), (5000, 5)] {
            let now = start + Duration::from_millis(after);
            assert_eq!(admitted(&throttle, now), expected, "after {after} ms");
        }
    }

    #[test]
    fn clients_are_forgotten_when_their_supply_is_full() {
        let throttle = throttle(1, 10);
        let start = Instant::now();
        let clients = |from: u32| (from..from + 5000).map(|bits| Ipv4Addr::from_bits(bits).into());
        assert!(clients(0).all(|client| throttle.admit_at(client, start)));
        let later = start + Duration::from_secs(1);
        assert!(clients(5000).all(|client| throttle.admit_at(client, later)));
        assert!(throttle.supplies.lock().unwrap().full_at.len() <= 8192);
    }
}
