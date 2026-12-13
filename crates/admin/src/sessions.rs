use rusqlite::OptionalExtension;

use crate::{
    database::{Database, now},
    secret::{hash_key, new_key},
    tokens::{Account, read_account},
};

const MINUTE: i64 = 60;
/// Without any request.
const IDLE: i64 = 60 * MINUTE;
/// Even with requests.
const LONGEST: i64 = 12 * 60 * MINUTE;

/// Sessions of users who have logged in. Only the hashes of their keys are stored.
impl Database {
    /// Returns the key of the new session.
    pub fn create_session(&self, user: &str) -> Result<String, String> {
        let key = new_key()?;
        let create = || {
            let database = self.connection();
            database.execute(
                "DELETE FROM session WHERE used <= ?1 OR created <= ?2",
                (now() - IDLE, now() - LONGEST),
            )?;
            database.execute(
                "INSERT INTO session (hash, user, created, used) VALUES (?1, ?2, ?3, ?3)",
                (hash_key(&key), user, now()),
            )
        };
        create().map_err(|e| e.to_string())?;
        Ok(key)
    }

    /// The user of a session that has not expired. Counts as a use of it.
    pub fn find_session(&self, key: &str) -> Result<Option<Account>, String> {
        let find = || {
            let database = self.connection();
            let account = database
                .query_row(
                    "SELECT name, role FROM session JOIN user ON user = name
                     WHERE hash = ?1 AND used > ?2 AND created > ?3",
                    (hash_key(key), now() - IDLE, now() - LONGEST),
                    read_account,
                )
                .optional()?;
            if account.is_some() {
                // Not with every request, because each change is written to disk.
                database.execute(
                    "UPDATE session SET used = ?2 WHERE hash = ?1 AND used < ?2 - ?3",
                    (hash_key(key), now(), MINUTE),
                )?;
            }
            Ok::<_, rusqlite::Error>(account)
        };
        find().map_err(|e| e.to_string())
    }

    pub fn end_session(&self, key: &str) -> Result<(), String> {
        let ended = self
            .connection()
            .execute("DELETE FROM session WHERE hash = ?1", [hash_key(key)]);
        ended.map(|_| ()).map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{database::tests::Directory, tokens::Role};

    #[test]
    fn sessions_end() {
        let directory = Directory::new("sessions");
        let database = Database::open(&directory.0).unwrap();
        database.create_user("kim", Role::Operator).unwrap();
        let start = || database.create_session("kim").unwrap();
        let works = |key: &str| database.find_session(key).unwrap().is_some();
        let set = |column: &str, age: i64| {
            let change = format!("UPDATE session SET {column} = ?1");
            database
                .connection()
                .execute(&change, [now() - age])
                .unwrap();
        };

        let (first, second) = (start(), start());
        assert!(!works("") && works(&first) && works(&second));
        database.end_session(&first).unwrap();
        assert!(!works(&first) && works(&second));

        set("used", IDLE - MINUTE);
        assert!(works(&second));
        set("created", LONGEST);
        assert!(!works(&second), "it was used until now");
        let third = start();
        set("used", IDLE);
        assert!(!works(&third));

        let fourth = start();
        database.reset_password("kim").unwrap();
        assert!(!works(&fourth));
        let fifth = start();
        database.delete_user("kim").unwrap();
        database.create_user("kim", Role::Administrator).unwrap();
        assert!(!works(&fifth), "it belonged to another user");
    }
}
