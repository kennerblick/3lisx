use std::{
    error::Error,
    fmt::{self, Display, Formatter},
    time::Duration,
};

use tokio::time::Instant;

/// How slow a client may be. Nobody may keep a request open with a few bytes now and then.
#[derive(Debug, Clone, Copy, Default)]
pub struct MinRate {
    /// 0 if any client is fast enough.
    pub bytes_per_second: u32,
    /// How far a client may fall behind.
    pub patience: Duration,
}

impl MinRate {
    fn time_for(&self, bytes: usize) -> Duration {
        let bytes = u64::try_from(bytes).unwrap_or(u64::MAX);
        let rate = u64::from(self.bytes_per_second.max(1));
        Duration::from_millis(bytes.saturating_mul(1000) / rate)
    }
}

/// Measures only the time in which the client has to act. The silence of a backend does not
/// count, so answers that send an event now and then are no problem.
pub struct Pace {
    rate: MinRate,
    /// Time that the client took longer than it should have.
    behind: Duration,
    turn: Option<Turn>,
}

struct Turn {
    started: Instant,
    /// For what the client got at the beginning.
    allowed: Duration,
}

#[derive(Debug)]
pub struct TooSlow;

impl Display for TooSlow {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_str("the client is slower than min_client_rate allows")
    }
}

impl Error for TooSlow {}

impl Pace {
    pub fn new(rate: MinRate) -> Self {
        Self {
            rate,
            behind: Duration::ZERO,
            turn: None,
        }
    }

    /// It is the turn of the client, which has to accept `bytes` or to send something.
    pub fn wait_for_client(&mut self, bytes: usize) {
        let allowed = self.rate.time_for(bytes);
        self.turn.get_or_insert_with(|| Turn {
            started: Instant::now(),
            allowed,
        });
    }

    /// The client has acted, and sent `bytes` if it was about to send.
    pub fn proceed(&mut self, bytes: usize) -> Result<(), TooSlow> {
        if self.rate.bytes_per_second == 0 {
            return Ok(());
        }
        let mut allowed = self.rate.time_for(bytes);
        if let Some(turn) = self.turn.take() {
            self.behind += turn.started.elapsed();
            allowed += turn.allowed;
        }
        self.behind = self.behind.saturating_sub(allowed);
        match self.behind > self.rate.patience {
            true => Err(TooSlow),
            false => Ok(()),
        }
    }

    /// When the client is too slow if it does nothing until then.
    pub fn deadline(&self) -> Option<Instant> {
        let turn = self.turn.as_ref()?;
        let remaining = (self.rate.patience + turn.allowed).saturating_sub(self.behind);
        (self.rate.bytes_per_second > 0).then(|| turn.started + remaining)
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::advance;

    use super::*;

    const PATIENCE: Duration = Duration::from_secs(30);

    fn pace(bytes_per_second: u32) -> Pace {
        Pace::new(MinRate {
            bytes_per_second,
            patience: PATIENCE,
        })
    }

    /// How many times the client can send `bytes` after `seconds`.
    async fn rounds(pace: &mut Pace, seconds: u64, bytes: usize) -> usize {
        for round in 0..1000 {
            pace.wait_for_client(0);
            advance(Duration::from_secs(seconds)).await;
            if pace.proceed(bytes).is_err() {
                return round;
            }
        }
        1000
    }

    #[tokio::test(start_paused = true)]
    async fn only_slow_clients_fall_behind() {
        assert_eq!(rounds(&mut pace(500), 10, 1).await, 3);
        assert_eq!(rounds(&mut pace(500), 10, 5000).await, 1000);
        assert_eq!(rounds(&mut pace(500), 31, 1).await, 0);
        assert_eq!(rounds(&mut pace(0), 1000, 0).await, 1000);
    }

    #[tokio::test(start_paused = true)]
    async fn earlier_speed_does_not_help_later() {
        let mut pace = pace(500);
        assert!(pace.proceed(1 << 30).is_ok());
        assert_eq!(rounds(&mut pace, 10, 1).await, 3);
    }

    #[tokio::test(start_paused = true)]
    async fn more_bytes_give_more_time() {
        let mut pace = pace(500);
        assert!(pace.deadline().is_none());
        pace.wait_for_client(5000);
        let expected = Instant::now() + PATIENCE + Duration::from_secs(10);
        assert_eq!(pace.deadline(), Some(expected));
        advance(Duration::from_secs(30)).await;
        assert!(pace.proceed(0).is_ok());

        pace.wait_for_client(0);
        let expected = Instant::now() + Duration::from_secs(10);
        assert_eq!(pace.deadline(), Some(expected));
    }
}
