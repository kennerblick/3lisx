use rusqlite::OptionalExtension;

use crate::{
    database::{Database, now},
    one_time_code::Secret,
    secret::{hash_key, new_password},
    sessions::end_others,
};

const RECOVERY_CODES: usize = 10;
/// Longer than codes are valid, in case the clock is set back.
const KEPT_PERIODS: i64 = 100;

/// What users need besides their password, if they want that.
impl Database {
    /// How many recovery codes are left, `None` without a second factor.
    pub fn second_factor(&self, user: &str) -> Result<Option<u32>, String> {
        self.connection()
            .query_row(
                "SELECT (SELECT count(*) FROM recovery_code WHERE user = ?1)
                 FROM second_factor WHERE user = ?1",
                [user],
                |row| row.get(0),
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    /// Returns the recovery codes, or `None` if there already is a second factor. Ends all
    /// sessions except this one, because they started without it. The code of `period` has
    /// been used.
    pub fn add_second_factor(
        &self,
        user: &str,
        secret: &str,
        period: i64,
        session: &str,
    ) -> Result<Option<Vec<String>>, String> {
        let codes: Result<Vec<_>, _> = (0..RECOVERY_CODES).map(|_| new_password()).collect();
        let codes = codes?;
        let add = || {
            let mut database = self.connection();
            let change = database.transaction()?;
            let added = change.execute(
                "INSERT INTO second_factor (user, secret) VALUES (?1, ?2)
                 ON CONFLICT DO NOTHING",
                (user, secret),
            )?;
            if added == 0 {
                return Ok(false);
            }
            change.execute("INSERT INTO used_code VALUES (?1, ?2)", (user, period))?;
            for code in &codes {
                change.execute(
                    "INSERT INTO recovery_code (hash, user) VALUES (?1, ?2)",
                    (hash_key(code), user),
                )?;
            }
            end_others(&change, user, session)?;
            change.commit()?;
            Ok::<_, rusqlite::Error>(true)
        };
        let added = add().map_err(|e| e.to_string())?;
        Ok(added.then_some(codes))
    }

    /// Whether this is a code of the app or a recovery code. Each one works once.
    pub fn use_code(&self, user: &str, code: &str) -> Result<bool, String> {
        let use_up = || {
            let mut database = self.connection();
            let change = database.transaction()?;
            let secret: Option<String> = change
                .query_row(
                    "SELECT secret FROM second_factor WHERE user = ?1",
                    [user],
                    |row| row.get(0),
                )
                .optional()?;
            let secret = secret.and_then(|secret| Secret::parse(&secret));
            let used = match secret.and_then(|secret| secret.period_of(code, now())) {
                Some(period) => {
                    change.execute(
                        "DELETE FROM used_code WHERE user = ?1 AND period < ?2",
                        (user, period - KEPT_PERIODS),
                    )?;
                    change.execute(
                        "INSERT INTO used_code VALUES (?1, ?2) ON CONFLICT DO NOTHING",
                        (user, period),
                    )?
                }
                None => change.execute(
                    "DELETE FROM recovery_code WHERE user = ?1 AND hash = ?2",
                    (user, hash_key(code)),
                )?,
            };
            change.commit()?;
            Ok::<_, rusqlite::Error>(used)
        };
        use_up().map(|n| n > 0).map_err(|e| e.to_string())
    }

    /// Whether there was one. Ends all sessions except this one, as somebody else may have
    /// started them.
    pub fn remove_second_factor(&self, user: &str, session: &str) -> Result<bool, String> {
        let remove = || {
            let mut database = self.connection();
            let change = database.transaction()?;
            let removed = change.execute("DELETE FROM second_factor WHERE user = ?1", [user])?;
            if removed > 0 {
                end_others(&change, user, session)?;
            }
            change.commit()?;
            Ok::<_, rusqlite::Error>(removed > 0)
        };
        remove().map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{database::tests::Directory, secret::new_shared_secret, tokens::Role};

    #[test]
    fn recovery_codes_belong_to_one_user_and_work_once() {
        let directory = Directory::new("second-factor");
        let database = Database::open(&directory.0).unwrap();
        let add = |user: &str| {
            let secret = new_shared_secret().unwrap();
            database.add_second_factor(user, &secret, 0, "").unwrap()
        };
        for user in ["kim", "lou"] {
            database.create_user(user, Role::Operator).unwrap();
        }
        assert_eq!(database.second_factor("kim").unwrap(), None);
        let codes = add("kim").unwrap();
        assert!(add("lou").is_some());
        assert!(add("kim").is_none(), "already there");

        assert!(!database.use_code("lou", &codes[0]).unwrap());
        assert!(database.use_code("kim", &codes[0]).unwrap());
        assert!(!database.use_code("kim", &codes[0]).unwrap());
        assert_eq!(database.second_factor("kim").unwrap(), Some(9));

        assert!(database.remove_second_factor("kim", "").unwrap());
        assert!(!database.remove_second_factor("kim", "").unwrap());
        assert!(!database.use_code("kim", &codes[1]).unwrap());
        assert!(database.delete_user("lou").unwrap());
        assert_eq!(database.second_factor("lou").unwrap(), None);
    }

    #[test]
    fn a_code_of_the_future_does_not_use_up_the_current_one() {
        let directory = Directory::new("future-code");
        let database = Database::open(&directory.0).unwrap();
        database.create_user("kim", Role::Operator).unwrap();
        let secret = new_shared_secret().unwrap();
        database.add_second_factor("kim", &secret, 0, "").unwrap();
        let app = Secret::parse(&secret).unwrap();
        let start = now();
        let [current, next] = [0, 30].map(|ahead| app.code_at(start + ahead));
        let use_code = |code| database.use_code("kim", code).unwrap();
        assert!(use_code(&next) && use_code(&current));
        assert!(
            !use_code(&current) && !use_code(&next),
            "each one works once"
        );
    }

    #[test]
    fn removing_it_ends_the_other_sessions() {
        let directory = Directory::new("factor-sessions");
        let database = Database::open(&directory.0).unwrap();
        database.create_user("kim", Role::Operator).unwrap();
        let secret = new_shared_secret().unwrap();
        database.add_second_factor("kim", &secret, 0, "").unwrap();
        let start = || database.create_session("kim", "").unwrap();
        let (own, other) = (start(), start());
        assert!(database.remove_second_factor("kim", &own).unwrap());
        assert!(database.find_session(&own).unwrap().is_some());
        assert!(database.find_session(&other).unwrap().is_none());
    }
}
