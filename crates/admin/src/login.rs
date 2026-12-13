use std::{
    collections::HashMap,
    net::IpAddr,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use axum::http::StatusCode;
use tokio::{sync::Semaphore, task::spawn_blocking};

use crate::{database::Database, problem::Problem, users::LONGEST_PASSWORD};

const ATTEMPTS: u32 = 5;
pub const PAUSE: Duration = Duration::from_secs(15 * 60);
/// Each one needs 19 MiB of memory.
const CHECKS_AT_A_TIME: usize = 2;

/// Checks passwords, but not too many.
pub struct Login {
    database: Arc<Database>,
    checks: Arc<Semaphore>,
    failed: Mutex<HashMap<IpAddr, Failures>>,
}

struct Failures {
    number: u32,
    first: Instant,
}

impl Login {
    pub fn new(database: Arc<Database>) -> Self {
        Self {
            database,
            checks: Arc::new(Semaphore::new(CHECKS_AT_A_TIME)),
            failed: Mutex::default(),
        }
    }

    /// Whether the password is right. Refused after too many mistakes from one address.
    pub async fn check(&self, client: IpAddr, name: &str, password: &str) -> Result<bool, Problem> {
        if !self.admit(client) {
            let message = "too many attempts, try again in 15 minutes";
            return Err(Problem::new(StatusCode::TOO_MANY_REQUESTS, message));
        }
        if password.len() > LONGEST_PASSWORD {
            return Ok(false);
        }
        let (name, password) = (name.to_owned(), password.to_owned());
        let right = self.slowly(move |database| database.check_password(&name, &password));
        let right = right.await?;
        if right {
            self.failures(|failed| failed.remove(&network(client)));
        }
        Ok(right)
    }

    pub async fn set_password(&self, name: &str, password: &str) -> Result<bool, Problem> {
        let (name, password) = (name.to_owned(), password.to_owned());
        self.slowly(move |database| database.set_password(&name, &password))
            .await
    }

    async fn slowly<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Database) -> Result<T, String> + Send + 'static,
    ) -> Result<T, Problem> {
        let permit = self.checks.clone().acquire_owned().await;
        let permit = permit.map_err(|e| Problem::internal(e.to_string()))?;
        let database = self.database.clone();
        let result = spawn_blocking(move || {
            let _permit = permit;
            work(&database)
        });
        result
            .await
            .map_err(|e| Problem::internal(e.to_string()))?
            .map_err(Problem::internal)
    }

    /// Counts every attempt as a failure until it succeeds, so that many at the same time
    /// do not help.
    fn admit(&self, client: IpAddr) -> bool {
        self.failures(|failed| {
            failed.retain(|_, failures| failures.first.elapsed() < PAUSE);
            let failures = failed.entry(network(client)).or_insert(Failures {
                number: 0,
                first: Instant::now(),
            });
            failures.number = failures.number.saturating_add(1);
            failures.number <= ATTEMPTS
        })
    }

    fn failures<T>(&self, work: impl FnOnce(&mut HashMap<IpAddr, Failures>) -> T) -> T {
        work(&mut self.failed.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// With IPv6, a single customer usually gets a whole /64 network.
fn network(address: IpAddr) -> IpAddr {
    match address.to_canonical() {
        IpAddr::V6(v6) => IpAddr::V6((u128::from(v6) >> 64 << 64).into()),
        v4 => v4,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_share_their_attempts() {
        let network = |address: &str| network(address.parse().unwrap()).to_string();
        assert_eq!(network("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::");
        assert_eq!(network("::ffff:192.0.2.7"), "192.0.2.7");
        assert_eq!(network("192.0.2.7"), "192.0.2.7");
    }
}
