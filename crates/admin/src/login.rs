use std::{net::IpAddr, sync::Arc, time::Duration};

use axum::http::StatusCode;
use elisx_proxy::event;
use tokio::{sync::Semaphore, task::spawn_blocking, time::sleep};

use crate::{
    attempts::{Attempts, PAUSE, Source, Verdict, judge},
    database::{Database, LONGEST_NAME},
    problem::Problem,
    users::LONGEST_PASSWORD,
};

/// Each one needs 19 MiB of memory.
const CHECKS_AT_A_TIME: usize = 2;
/// Including those that wait for the others.
const MOST_CHECKS: usize = 10;

/// Checks passwords, but not too many.
pub struct Login {
    database: Arc<Database>,
    checks: Arc<Semaphore>,
    places: Semaphore,
    failed: Attempts,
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

impl Login {
    pub fn new(database: Arc<Database>) -> Self {
        Self {
            database,
            checks: Arc::new(Semaphore::new(CHECKS_AT_A_TIME)),
            places: Semaphore::new(MOST_CHECKS),
            failed: Attempts::default(),
        }
    }

    /// Whether the password is right. Slower, and from other machines refused, after too many
    /// mistakes.
    pub async fn check(&self, client: IpAddr, name: &str, password: &str) -> Result<bool, Problem> {
        let right = self.check_password(client, name, password).await?;
        if right {
            self.failed.forget(&Source::of(client));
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
            let codes = Source::Codes(name.into());
            self.admit(&codes).await?;
            let right = self.database.use_code(name, code);
            if !right.map_err(Problem::internal)? {
                return Ok(Proof::WrongCode);
            }
            self.failed.forget(&codes);
        }
        self.failed.forget(&Source::of(client));
        Ok(Proof::Complete)
    }

    async fn check_password(
        &self,
        client: IpAddr,
        name: &str,
        password: &str,
    ) -> Result<bool, Problem> {
        self.admit(&Source::of(client)).await?;
        if name.len() > LONGEST_NAME || password.len() > LONGEST_PASSWORD {
            return Ok(false);
        }
        let passwords = Source::Passwords(name.into());
        self.admit(&passwords).await?;
        let (name, password) = (name.to_owned(), password.to_owned());
        let right = self
            .slowly(move |database| database.check_password(&name, &password))
            .await?;
        if right {
            self.failed.forget(&passwords);
        }
        Ok(right)
    }

    pub async fn set_password(&self, name: &str, password: &str) -> Result<bool, Problem> {
        let (name, password) = (name.to_owned(), password.to_owned());
        self.slowly(move |database| database.set_password(&name, &password))
            .await
    }

    /// Refuses instead of letting many wait: each one occupies a connection.
    async fn slowly<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Database) -> Result<T, String> + Send + 'static,
    ) -> Result<T, Problem> {
        let _place = self.places.try_acquire().map_err(|_| {
            let message = "too many passwords are being checked, try again";
            Problem::too_many(message, Duration::from_secs(5))
        })?;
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

    /// Waits as long as the failures before demand it.
    async fn admit(&self, source: &Source) -> Result<(), Problem> {
        let number = self.failed.count(source);
        self.warn(source, number);
        match judge(source, number) {
            Verdict::Wait(delay) => {
                sleep(delay).await;
                Ok(())
            }
            Verdict::Refuse => {
                let message = "too many attempts, try again in 15 minutes";
                Err(Problem::too_many(message, PAUSE))
            }
        }
    }

    /// Only for users that exist, and rarely: everybody can cause this.
    fn warn(&self, source: &Source, number: u32) {
        let Source::Passwords(name) = source else {
            return;
        };
        if !matches!(number, 20 | 200 | 2_000 | 20_000) {
            return;
        }
        let detail = format!("{number} attempts with wrong passwords, somebody may be guessing");
        event("password guessing", format!("{name:?}: {detail}"));
        let recorded = self
            .database
            .has_user(name)
            .and_then(|exists| match exists {
                true => {
                    let recorded = self.database.record(name, "POST /session", false, &detail);
                    recorded.map(|_| ())
                }
                false => Ok(()),
            });
        if let Err(message) = recorded {
            event("audit log not written", message);
        }
    }

    pub fn tidy(&self) {
        self.failed.tidy();
    }
}

#[cfg(test)]
mod tests {
    use tokio::{task::JoinSet, time::Instant};

    use super::*;
    use crate::{database::tests::Directory, secret::new_shared_secret, tokens::Role};

    fn address(host: u8) -> IpAddr {
        [192, 0, 2, host].into()
    }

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
            let proof = login.check_both(address(host), "kim", &password, code);
            proof.await.map_err(|problem| problem.status)
        };

        assert_eq!(attempt(0, "").await, Ok(Proof::CodeMissing));
        assert_eq!(attempt(0, "x").await, Ok(Proof::WrongCode));
        assert_eq!(attempt(0, &codes[0]).await, Ok(Proof::Complete));
        for host in 1..=5 {
            assert_eq!(attempt(host, "x").await, Ok(Proof::WrongCode));
        }
        let refused = Err(StatusCode::TOO_MANY_REQUESTS);
        assert_eq!(attempt(6, &codes[1]).await, refused);

        login.failed.forget(&Source::Codes("kim".into()));
        for _ in 0..5 {
            assert_eq!(attempt(7, "").await, Ok(Proof::CodeMissing));
        }
        assert_eq!(attempt(7, &codes[1]).await, refused, "one address");
    }

    #[tokio::test(start_paused = true)]
    async fn guessing_passwords_gets_slower_from_many_addresses() {
        let directory = Directory::new("guessing-passwords");
        let database = Arc::new(Database::open(&directory.0).unwrap());
        let password = database.create_user("kim", Role::Operator).unwrap();
        let login = Login::new(database.clone());
        let mut slowest = Duration::ZERO;
        for host in 1..=20 {
            let start = Instant::now();
            assert!(
                !login
                    .check(address(host), "kim", &password[1..])
                    .await
                    .ok()
                    .unwrap()
            );
            slowest = start.elapsed();
        }
        assert!(slowest >= Duration::from_secs(30), "{slowest:?}");
        let alarm = &database.entries(None).unwrap()[0];
        assert!(alarm.who == "kim" && alarm.detail.starts_with("20 attempts"));

        let start = Instant::now();
        assert!(
            login
                .check(address(99), "kim", &password)
                .await
                .ok()
                .unwrap()
        );
        assert!(start.elapsed() >= Duration::from_secs(30));
        let start = Instant::now();
        assert!(
            login
                .check(address(99), "kim", &password)
                .await
                .ok()
                .unwrap()
        );
        assert!(
            start.elapsed() < Duration::from_secs(1),
            "counts again from zero"
        );
    }

    #[tokio::test]
    async fn few_passwords_wait_to_be_checked() {
        let directory = Directory::new("waiting");
        let database = Arc::new(Database::open(&directory.0).unwrap());
        let password = database.create_user("kim", Role::Operator).unwrap();
        let login = Arc::new(Login::new(database));
        let mut checks = JoinSet::new();
        for host in 0..40 {
            let (login, password) = (login.clone(), password.clone());
            // Names of their own, so that nobody is slowed down.
            let name = format!("user-{host}");
            checks.spawn(async move { login.check(address(host), &name, &password).await });
        }
        let results = checks.join_all().await;
        let refused = results.into_iter().filter_map(Result::err);
        let refused: Vec<_> = refused.map(|problem| problem.status).collect();
        assert_eq!(refused, [StatusCode::TOO_MANY_REQUESTS; 40 - MOST_CHECKS]);
    }
}
