use std::{
    collections::HashMap,
    mem,
    net::IpAddr,
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use elisx_config::RequestLimit;

use crate::clients::client;

/// Needs about 3 MB, twice for each throttle.
const MOST_CLIENTS: usize = 50_000;
/// For all throttles of a configuration, about 60 MB.
const MOST_CLIENTS_OF_ALL: usize = 10 * MOST_CLIENTS;

/// Limits how often every client may do something.
///
/// Each client has a supply of `burst` requests that refills at a steady rate. Only
/// the time when it is full again has to be known.
pub struct Throttle {
    refill_one: Duration,
    refill_all: Duration,
    most_clients: usize,
    supplies: Mutex<Supplies>,
}

/// Clients are forgotten all at once, which takes no longer with more of them. After
/// `refill_all`, the supplies of all old ones are full again, so nothing is lost. With too
/// many clients it happens earlier: somebody with that many addresses gains little by it, and
/// others must neither be refused nor use up the memory.
struct Supplies {
    new: HashMap<IpAddr, Instant>,
    old: HashMap<IpAddr, Instant>,
    forget_at: Instant,
}

impl Throttle {
    /// `number` is how many throttles share the memory.
    pub fn new(limit: &RequestLimit, number: usize) -> Self {
        let refill_one = Duration::from_secs(1) / limit.requests_per_second.max(1);
        Self {
            refill_one,
            refill_all: refill_one * limit.burst,
            most_clients: MOST_CLIENTS.min(MOST_CLIENTS_OF_ALL / number.max(1)),
            supplies: Mutex::new(Supplies {
                new: HashMap::new(),
                old: HashMap::new(),
                forget_at: Instant::now(),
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
        if now >= supplies.forget_at || supplies.new.len() >= self.most_clients {
            supplies.old = mem::take(&mut supplies.new);
            supplies.forget_at = now + self.refill_all;
        }
        let full_at = supplies.full_at(client).unwrap_or(now).max(now) + self.refill_one;
        if full_at > now + self.refill_all {
            return false;
        }
        supplies.new.insert(client, full_at);
        true
    }
}

impl Supplies {
    fn full_at(&self, client: IpAddr) -> Option<Instant> {
        self.new.get(&client).or(self.old.get(&client)).copied()
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv4Addr;

    use super::*;

    const CLIENT: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1));

    fn throttle(requests_per_second: u32, burst: u32) -> Throttle {
        let limit = RequestLimit {
            requests_per_second,
            burst,
        };
        Throttle::new(&limit, 1)
    }

    fn admitted(throttle: &Throttle, now: Instant) -> usize {
        (0..100).filter(|_| throttle.admit_at(CLIENT, now)).count()
    }

    fn known(throttle: &Throttle) -> usize {
        let supplies = throttle.supplies.lock().unwrap();
        supplies.new.len() + supplies.old.len()
    }

    /// Lets `count` other clients send a request.
    fn crowd(throttle: &Throttle, first: u32, count: usize, now: Instant) {
        let addresses = (first..).map(|bits| Ipv4Addr::from_bits(bits).into());
        for address in addresses.take(count) {
            assert!(throttle.admit_at(address, now));
        }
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
    fn forgetting_gives_no_additional_requests() {
        let throttle = throttle(10, 5);
        let start = Instant::now();
        let steps = (0..200).map(|step| start + Duration::from_millis(50) * step);
        let total: usize = steps.map(|now| admitted(&throttle, now)).sum();
        assert_eq!(total, 5 + 99);
    }

    #[test]
    fn used_supply_is_not_forgotten_while_others_come() {
        let throttle = throttle(1, 100);
        let start = Instant::now();
        assert_eq!(admitted(&throttle, start), 100);
        for seconds in (10..=90).step_by(10) {
            crowd(&throttle, 0, 1, start + Duration::from_secs(seconds));
        }
        assert_eq!(admitted(&throttle, start + Duration::from_secs(91)), 91);
    }

    #[test]
    fn clients_are_forgotten_when_their_supply_is_full() {
        let throttle = throttle(1, 10);
        let start = Instant::now();
        crowd(&throttle, 0, 5000, start);
        let later = start + Duration::from_secs(11);
        crowd(&throttle, 5000, 1, later);
        assert_eq!(known(&throttle), 5001);
        crowd(&throttle, 5000, 1, later + Duration::from_secs(11));
        assert_eq!(known(&throttle), 2);
    }

    #[test]
    fn many_clients_need_limited_memory_and_lock_nobody_out() {
        let throttle = throttle(1, 100);
        let now = Instant::now();
        crowd(&throttle, 0, 3 * MOST_CLIENTS, now);
        assert!(known(&throttle) <= 2 * MOST_CLIENTS);
        assert_eq!(admitted(&throttle, now), 100);
    }

    #[test]
    fn many_limits_share_the_memory() {
        let limit = RequestLimit {
            requests_per_second: 1,
            burst: 100,
        };
        let throttles: Vec<_> = (0..100).map(|_| Throttle::new(&limit, 100)).collect();
        let now = Instant::now();
        for throttle in &throttles {
            crowd(throttle, 0, 20_000, now);
            assert_eq!(admitted(throttle, now), 100);
        }
        let clients: usize = throttles.iter().map(known).sum();
        assert!(clients <= 2 * MOST_CLIENTS_OF_ALL, "{clients}");
    }
}
