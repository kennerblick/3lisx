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
    failed: Mutex<HashMap<Source, Failures>>,
}

#[derive(PartialEq, Eq, Hash)]
enum Source {
    Network(IpAddr),
    /// Somebody who knows the password of this user and guesses codes.
    User(String),
}

/// What somebody has proved with a password and a code.
#[derive(Debug, PartialEq, Eq)]
pub enum Proof {
    Complete,
    WrongPassword,
    CodeMissing,
    WrongCode,
}

impl Proof {
    /// For everything but `Complete`.
    pub fn problem(self, status: StatusCode, wrong_password: &str) -> Problem {
        let (detail, reason) = match self {
            Self::Complete | Self::WrongPassword => (wrong_password, None),
            Self::CodeMissing => (
                "the code of the second factor is missing",
                Some("code-missing"),
            ),
            Self::WrongCode => ("the code is wrong or was already used", Some("wrong-code")),
        };
        Problem {
            reason,
            ..Problem::new(status, detail)
        }
    }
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
        let right = self.check_password(client, name, password).await?;
        if right {
            self.forget(&Source::Network(network(client)));
        }
        Ok(right)
    }

    /// Also asks for a code if the user has a second factor. Refused after too many wrong
    /// codes for one user as well, no matter from where.
    pub async fn check_both(
        &self,
        client: IpAddr,
        name: &str,
        password: &str,
        code: &str,
    ) -> Result<Proof, Problem> {
        if !self.check_password(client, name, password).await? {
            return Ok(Proof::WrongPassword);
        }
        let factor = self.database.second_factor(name);
        if factor.map_err(Problem::internal)?.is_some() {
            if code.is_empty() {
                return Ok(Proof::CodeMissing);
            }
            self.admit(Source::User(name.into()))?;
            let right = self.database.use_code(name, code);
            if !right.map_err(Problem::internal)? {
                return Ok(Proof::WrongCode);
            }
            self.forget(&Source::User(name.into()));
        }
        self.forget(&Source::Network(network(client)));
        Ok(Proof::Complete)
    }

    async fn check_password(
        &self,
        client: IpAddr,
        name: &str,
        password: &str,
    ) -> Result<bool, Problem> {
        self.admit(Source::Network(network(client)))?;
        if password.len() > LONGEST_PASSWORD {
            return Ok(false);
        }
        let (name, password) = (name.to_owned(), password.to_owned());
        self.slowly(move |database| database.check_password(&name, &password))
            .await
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
    fn admit(&self, source: Source) -> Result<(), Problem> {
        let number = self.failures(|failed| {
            failed.retain(|_, failures| failures.first.elapsed() < PAUSE);
            let failures = failed.entry(source).or_insert(Failures {
                number: 0,
                first: Instant::now(),
            });
            failures.number = failures.number.saturating_add(1);
            failures.number
        });
        if number <= ATTEMPTS {
            return Ok(());
        }
        let message = "too many attempts, try again in 15 minutes";
        Err(Problem::new(StatusCode::TOO_MANY_REQUESTS, message))
    }

    fn forget(&self, source: &Source) {
        self.failures(|failed| failed.remove(source));
    }

    fn failures<T>(&self, work: impl FnOnce(&mut HashMap<Source, Failures>) -> T) -> T {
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
    use crate::{database::tests::Directory, secret::new_shared_secret, tokens::Role};

    #[tokio::test]
    async fn guessing_codes_does_not_help_from_many_addresses() {
        let directory = Directory::new("guessing-codes");
        let database = Arc::new(Database::open(&directory.0).unwrap());
        let password = database.create_user("kim", Role::Operator).unwrap();
        let secret = new_shared_secret().unwrap();
        let codes = database.add_second_factor("kim", &secret, 0, "").unwrap();
        let codes = &codes.unwrap();
        let login = Login::new(database);
        let attempt = async |host: u8, code: &str| {
            let address = IpAddr::from([192, 0, 2, host]);
            let proof = login.check_both(address, "kim", &password, code).await;
            proof.map_err(|problem| problem.status)
        };

        assert_eq!(attempt(0, "").await, Ok(Proof::CodeMissing));
        assert_eq!(attempt(0, "x").await, Ok(Proof::WrongCode));
        assert_eq!(attempt(0, &codes[0]).await, Ok(Proof::Complete));
        for host in 1..=5 {
            assert_eq!(attempt(host, "x").await, Ok(Proof::WrongCode));
        }
        let refused = Err(StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(attempt(6, &codes[1]).await, refused);

        login.forget(&Source::User("kim".into()));
        for _ in 0..5 {
            assert_eq!(attempt(7, "").await, Ok(Proof::CodeMissing));
        }
        assert_eq!(attempt(7, &codes[1]).await, refused, "one address");
    }

    #[test]
    fn neighbours_share_their_attempts() {
        let network = |address: &str| network(address.parse().unwrap()).to_string();
        assert_eq!(network("2001:db8:1:2:3:4:5:6"), "2001:db8:1:2::");
        assert_eq!(network("::ffff:192.0.2.7"), "192.0.2.7");
        assert_eq!(network("192.0.2.7"), "192.0.2.7");
    }
}
