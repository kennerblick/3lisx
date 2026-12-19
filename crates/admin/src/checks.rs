use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use tokio::sync::OwnedMutexGuard;

use crate::problem::Problem;

const MOST: u32 = 30;
const PERIOD: Duration = Duration::from_secs(60);

/// Lets every account check configurations one after the other, and not too often.
#[derive(Default)]
pub struct Checks(Mutex<HashMap<String, Recent>>);

struct Recent {
    since: Instant,
    number: u32,
    running: Arc<tokio::sync::Mutex<()>>,
}

/// To be kept until the check has ended.
pub type Turn = OwnedMutexGuard<()>;

impl Checks {
    /// Waits for the check of the same account that is running.
    pub async fn turn(&self, account: &str) -> Result<Turn, Problem> {
        let running = self.count(account)?;
        Ok(running.lock_owned().await)
    }

    fn count(&self, account: &str) -> Result<Arc<tokio::sync::Mutex<()>>, Problem> {
        let mut accounts = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let recent = accounts.entry(account.into()).or_insert_with(|| Recent {
            since: Instant::now(),
            number: 0,
            running: Arc::default(),
        });
        if recent.since.elapsed() >= PERIOD {
            (recent.since, recent.number) = (Instant::now(), 0);
        }
        if recent.number == MOST {
            let message = "at most 30 checks in a minute are possible";
            return Err(Problem::too_many(message, PERIOD));
        }
        recent.number += 1;
        Ok(recent.running.clone())
    }
}

#[cfg(test)]
mod tests {
    use axum::http::StatusCode;
    use tokio::time::timeout;

    use super::*;

    #[tokio::test]
    async fn accounts_do_not_disturb_each_other() {
        let checks = Checks::default();
        let soon = Duration::from_millis(50);
        let first = checks.turn("a").await.ok();
        assert!(
            timeout(soon, checks.turn("a")).await.is_err(),
            "has to wait"
        );
        assert!(timeout(soon, checks.turn("b")).await.unwrap().is_ok());
        drop(first);

        for _ in 2..MOST {
            assert!(checks.turn("a").await.is_ok());
        }
        let refused = checks.turn("a").await.err().unwrap();
        assert_eq!(refused.status, StatusCode::TOO_MANY_REQUESTS);
        assert!(checks.turn("b").await.is_ok());

        let long_ago = Instant::now().checked_sub(PERIOD).unwrap();
        checks.0.lock().unwrap().get_mut("a").unwrap().since = long_ago;
        assert!(checks.turn("a").await.is_ok());
    }
}
