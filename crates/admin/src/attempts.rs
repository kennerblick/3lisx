use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use elisx_proxy::client as network;

/// How many mistakes have no consequence.
const FREE: u32 = 5;
pub const PAUSE: Duration = Duration::from_secs(15 * 60);
const LONGEST_DELAY: u64 = 30;
const MOST_SOURCES: usize = 10_000;

/// What failed attempts are counted for (ADR-0045).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    Network(IpAddr),
    /// Everybody who uses this machine, so nobody may be able to block it.
    ThisMachine,
    /// Passwords for this user, from anywhere.
    Passwords(String),
    /// Codes from somebody who knows the password of this user.
    Codes(String),
}

impl Source {
    pub fn of(client: IpAddr) -> Self {
        match client.to_canonical().is_loopback() {
            true => Self::ThisMachine,
            false => Self::Network(network(client)),
        }
    }

    /// Whether others could use the limit to lock somebody out. Then attempts only get slower.
    fn is_shared(&self) -> bool {
        matches!(self, Self::ThisMachine | Self::Passwords(_))
    }
}

/// What has to happen before the next attempt.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    Wait(Duration),
    Refuse,
}

struct Failures {
    number: u32,
    first: Instant,
    last: Instant,
}

impl Failures {
    fn are_forgotten(&self, source: &Source) -> bool {
        let since = if source.is_shared() {
            self.last
        } else {
            self.first
        };
        since.elapsed() >= PAUSE
    }
}

/// Failed attempts of the last minutes.
#[derive(Default)]
pub struct Attempts(Mutex<HashMap<Source, Failures>>);

impl Attempts {
    /// Counts every attempt as a failure until it succeeds, so that many at the same time do
    /// not help. Returns how many there are.
    pub fn count(&self, source: &Source) -> u32 {
        let now = Instant::now();
        let mut failed = self.lock();
        if !failed.contains_key(source) && failed.len() >= MOST_SOURCES {
            make_room(&mut failed);
        }
        let new = || Failures {
            number: 0,
            first: now,
            last: now,
        };
        let failures = failed.entry(source.clone()).or_insert_with(new);
        if failures.are_forgotten(source) {
            *failures = new();
        }
        failures.number = failures.number.saturating_add(1);
        failures.last = now;
        failures.number
    }

    pub fn forget(&self, source: &Source) {
        self.lock().remove(source);
    }

    pub fn tidy(&self) {
        self.lock()
            .retain(|source, failures| !failures.are_forgotten(source));
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<Source, Failures>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn judge(source: &Source, number: u32) -> Verdict {
    let mistakes = number.saturating_sub(FREE);
    match mistakes {
        0 => Verdict::Wait(Duration::ZERO),
        _ if source.is_shared() => {
            let seconds = 1u64.checked_shl(mistakes - 1).unwrap_or(LONGEST_DELAY);
            Verdict::Wait(Duration::from_secs(seconds.min(LONGEST_DELAY)))
        }
        _ => Verdict::Refuse,
    }
}

/// Gives up the one with the fewest failures, so that inventing names does not hide an attack.
fn make_room(failed: &mut HashMap<Source, Failures>) {
    let least = failed
        .iter()
        .min_by_key(|(_, failures)| (failures.number, failures.last));
    if let Some(source) = least.map(|(source, _)| source.clone()) {
        failed.remove(&source);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attempts_get_slower_or_are_refused() {
        let wait = |seconds| Verdict::Wait(Duration::from_secs(seconds));
        let passwords = Source::Passwords("kim".into());
        for source in [&passwords, &Source::ThisMachine] {
            let delays = [1, 5, 6, 7, 8, 9, 10, 11, 12, 1000].map(|n| judge(source, n));
            let expected = [0, 0, 1, 2, 4, 8, 16, 30, 30, 30].map(wait);
            assert_eq!(delays, expected);
            assert_eq!(judge(source, u32::MAX), wait(30));
        }
        for source in [
            Source::of([192, 0, 2, 1].into()),
            Source::Codes("kim".into()),
        ] {
            assert_eq!(judge(&source, 5), wait(0));
            assert_eq!(judge(&source, 6), Verdict::Refuse);
        }
    }

    #[test]
    fn addresses_of_this_machine_count_together() {
        for address in ["127.0.0.1", "127.8.9.1", "::1", "::ffff:127.0.0.1"] {
            assert_eq!(Source::of(address.parse().unwrap()), Source::ThisMachine);
        }
        let of = |address: &str| Source::of(address.parse().unwrap());
        assert_eq!(of("2001:db8:1:2:3:4:5:6"), of("2001:db8:1:2::"));
        assert_ne!(of("192.0.2.7"), of("192.0.2.8"));
    }

    #[test]
    fn old_failures_are_forgotten() {
        let attempts = Attempts::default();
        let (shared, own) = (Source::Passwords("kim".into()), Source::Codes("kim".into()));
        let long_ago = Instant::now().checked_sub(PAUSE).unwrap();
        for source in [&shared, &own] {
            assert_eq!(attempts.count(source), 1);
            attempts.lock().get_mut(source).unwrap().first = long_ago;
        }
        assert_eq!(attempts.count(&own), 1, "counted from the first one");
        assert_eq!(attempts.count(&shared), 2, "counted from the last one");
        attempts.lock().get_mut(&shared).unwrap().last = long_ago;
        attempts.tidy();
        assert_eq!(attempts.lock().len(), 1);
    }

    #[test]
    fn invented_names_do_not_hide_an_attack() {
        let attempts = Attempts::default();
        let attacked = Source::Passwords("kim".into());
        attempts.count(&attacked);
        attempts.count(&attacked);
        for i in 0..=MOST_SOURCES {
            attempts.count(&Source::Passwords(i.to_string()));
        }
        assert_eq!(attempts.lock().len(), MOST_SOURCES);
        assert_eq!(attempts.count(&attacked), 3);
    }
}
