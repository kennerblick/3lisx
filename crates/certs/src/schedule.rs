use std::time::{Duration, SystemTime};

const MINUTE: Duration = Duration::from_secs(60);
const FIRST_RETRY: Duration = Duration::from_secs(10 * 60);
const LONGEST_RETRY: Duration = Duration::from_secs(6 * 3600);
const CHECK_INTERVAL: Duration = Duration::from_secs(6 * 3600);
const LONGEST_CHECK_INTERVAL: Duration = Duration::from_secs(24 * 3600);

#[derive(Debug, Clone, Copy)]
pub struct Period {
    pub start: SystemTime,
    pub end: SystemTime,
}

impl Period {
    fn length(self) -> Duration {
        self.end.duration_since(self.start).unwrap_or_default()
    }

    fn at(self, fraction: f64) -> SystemTime {
        self.start + self.length().mul_f64(fraction.clamp(0.0, 1.0))
    }
}

/// When to renew: at a point in the window that the authority suggests, or after
/// two thirds of the lifetime. `position` between 0 and 1 spreads the load. Never so
/// late that there is no time left for another attempt.
pub fn renewal_time(validity: Period, suggested: Option<Period>, position: f64) -> SystemTime {
    let time = match suggested {
        Some(window) => window.at(position),
        None => validity.at(2.0 / 3.0),
    };
    time.min(validity.at(0.9))
}

/// Whether somebody must have suggested to renew at this time, for example because the
/// authority is about to revoke the certificate.
pub fn is_early(validity: Period, now: SystemTime) -> bool {
    now < validity.at(0.5)
}

/// After an early renewal, its successor stays for a third of its lifetime. Otherwise an
/// authority that always suggests to renew at once would cause one order after another.
pub fn next_early_renewal(successor: Period) -> SystemTime {
    successor.at(1.0 / 3.0)
}

/// When to ask the authority again whether its suggestion has changed.
pub fn next_check(now: SystemTime, requested: Option<Duration>) -> SystemTime {
    let interval = requested.unwrap_or(CHECK_INTERVAL);
    now + interval.clamp(MINUTE, LONGEST_CHECK_INTERVAL)
}

/// The earliest time for the next order after a success. Without this pause, a
/// wrong system clock would lead to one order after another.
pub fn pause_after_success(validity: Period) -> Duration {
    validity.length() / 100
}

/// Authorities allow only a few failures per hour.
pub fn pause_after_failure(failures: u32) -> Duration {
    let factor = 2_u32.saturating_pow(failures.saturating_sub(1));
    FIRST_RETRY.saturating_mul(factor).min(LONGEST_RETRY)
}

#[cfg(test)]
mod tests {
    use std::time::UNIX_EPOCH;

    use super::*;

    const DAY: u64 = 24 * 3600;

    fn day(number: u64) -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(number * DAY)
    }

    fn period(start: u64, end: u64) -> Period {
        Period {
            start: day(start),
            end: day(end),
        }
    }

    #[test]
    fn suggestion_of_the_authority_wins() {
        let validity = period(0, 90);
        assert_eq!(renewal_time(validity, None, 0.5), day(60));
        let suggested = Some(period(40, 44));
        assert_eq!(renewal_time(validity, suggested, 0.0), day(40));
        assert_eq!(renewal_time(validity, suggested, 0.5), day(42));
        assert_eq!(renewal_time(validity, suggested, 1.0), day(44));
        let too_late = Some(period(88, 200));
        assert_eq!(renewal_time(validity, too_late, 0.5), day(81));
    }

    #[test]
    fn early_renewals_have_a_distance() {
        let validity = period(0, 90);
        assert!(is_early(validity, day(44)) && !is_early(validity, day(45)));
        assert_eq!(next_early_renewal(validity), day(30));
        // It must never keep a certificate until it expires.
        assert!(next_early_renewal(validity) < renewal_time(validity, None, 0.0));
    }

    #[test]
    fn reversed_periods_are_harmless() {
        assert_eq!(renewal_time(period(9, 3), None, 0.5), day(9));
    }

    #[test]
    fn pauses() {
        let minutes = |minutes: u64| Duration::from_secs(minutes * 60);
        let failures = [1, 2, 3, 4, 100].map(pause_after_failure);
        assert_eq!(failures, [10, 20, 40, 80, 360].map(minutes));
        assert_eq!(
            pause_after_success(period(0, 100)),
            Duration::from_secs(DAY)
        );
    }

    #[test]
    fn authority_cannot_stop_or_flood_the_checks() {
        let after = |requested| next_check(day(1), requested);
        assert_eq!(after(Some(Duration::ZERO)), day(1) + MINUTE);
        assert_eq!(after(Some(Duration::MAX)), day(2));
        assert_eq!(after(None), day(1) + CHECK_INTERVAL);
    }
}
