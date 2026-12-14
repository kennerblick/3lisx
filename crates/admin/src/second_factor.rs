use rusqlite::OptionalExtension;

use crate::{
    database::{Database, now},
    one_time_code::Secret,
    secret::{hash_key, new_password},
};

const RECOVERY_CODES: usize = 10;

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
                "INSERT INTO second_factor (user, secret, used) VALUES (?1, ?2, ?3)
                 ON CONFLICT DO NOTHING",
                (user, secret, period),
            )?;
            if added == 0 {
                return Ok(false);
            }
            for code in &codes {
                change.execute(
                    "INSERT INTO recovery_code (hash, user) VALUES (?1, ?2)",
                    (hash_key(code), user),
                )?;
            }
            change.execute(
                "DELETE FROM session WHERE user = ?1 AND hash <> ?2",
                (user, hash_key(session)),
            )?;
            change.commit()?;
            Ok::<_, rusqlite::Error>(true)
        };
        let added = add().map_err(|e| e.to_string())?;
        Ok(added.then_some(codes))
    }

    /// Whether this is a code of the app or a recovery code. Each one works once.
    pub fn use_code(&self, user: &str, code: &str) -> Result<bool, String> {
        let use_up = || {
            let database = self.connection();
            let secret: Option<String> = database
                .query_row(
                    "SELECT secret FROM second_factor WHERE user = ?1",
                    [user],
                    |row| row.get(0),
                )
                .optional()?;
            let secret = secret.and_then(|secret| Secret::parse(&secret));
            match secret.and_then(|secret| secret.period_of(code, now())) {
                Some(period) => database.execute(
                    "UPDATE second_factor SET used = ?2 WHERE user = ?1 AND used < ?2",
                    (user, period),
                ),
                None => database.execute(
                    "DELETE FROM recovery_code WHERE user = ?1 AND hash = ?2",
                    (user, hash_key(code)),
                ),
            }
        };
        use_up().map(|n| n > 0).map_err(|e| e.to_string())
    }

    /// Whether there was one.
    pub fn remove_second_factor(&self, user: &str) -> Result<bool, String> {
        let removed = self
            .connection()
            .execute("DELETE FROM second_factor WHERE user = ?1", [user]);
        removed.map(|n| n > 0).map_err(|e| e.to_string())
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

        assert!(database.remove_second_factor("kim").unwrap());
        assert!(!database.remove_second_factor("kim").unwrap());
        assert!(!database.use_code("kim", &codes[1]).unwrap());
        assert!(database.delete_user("lou").unwrap());
        assert_eq!(database.second_factor("lou").unwrap(), None);
    }
}
