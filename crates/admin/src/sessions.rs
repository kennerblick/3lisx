use rusqlite::{Connection, OptionalExtension, Row};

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
/// For each user.
const MOST: u32 = 20;

/// What is known about a session.
pub struct Session {
    /// The beginning of its hash, which does not give access.
    pub id: String,
    /// Where it was started.
    pub client: String,
    /// Unix time, as well as `used`.
    pub created: i64,
    pub used: i64,
    /// Whether it is the one that asks.
    pub current: bool,
}

/// Sessions of users who have logged in. Only the hashes of their keys are stored.
impl Database {
    /// Returns the key of the new session. Ends those that were not used for the longest if the
    /// user has too many.
    pub fn create_session(&self, user: &str, client: &str) -> Result<String, String> {
        let key = new_key()?;
        let create = || {
            let database = self.connection();
            database.execute(
                "DELETE FROM session WHERE used <= ?1 OR created <= ?2",
                (now() - IDLE, now() - LONGEST),
            )?;
            database.execute(
                "INSERT INTO session (hash, user, created, used, client)
                 VALUES (?1, ?2, ?3, ?3, ?4)",
                (hash_key(&key), user, now(), client),
            )?;
            database.execute(
                "DELETE FROM session WHERE rowid IN (
                     SELECT rowid FROM session WHERE user = ?1
                     ORDER BY used DESC, rowid DESC LIMIT -1 OFFSET ?2)",
                (user, MOST),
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

    /// The newest first. `current` is the key of the one that asks.
    pub fn sessions(&self, user: &str, current: &str) -> Result<Vec<Session>, String> {
        let database = self.connection();
        let list = || {
            let mut query = database.prepare(
                "SELECT lower(hex(substr(hash, 1, 8))), client, created, used, hash = ?2
                 FROM session WHERE user = ?1 AND used > ?3 AND created > ?4
                 ORDER BY created DESC, rowid DESC",
            )?;
            let values = (user, hash_key(current), now() - IDLE, now() - LONGEST);
            query
                .query_map(values, read)?
                .collect::<rusqlite::Result<_>>()
        };
        list().map_err(|e| e.to_string())
    }

    /// Whether the user had such a session.
    pub fn end_session_of(&self, user: &str, id: &str) -> Result<bool, String> {
        let ended = self.connection().execute(
            "DELETE FROM session WHERE user = ?1 AND lower(hex(substr(hash, 1, 8))) = ?2",
            (user, id),
        );
        ended.map(|n| n > 0).map_err(|e| e.to_string())
    }
}

/// Ends all sessions of a user except the one with this key.
pub(crate) fn end_others(database: &Connection, user: &str, key: &str) -> rusqlite::Result<()> {
    let end = "DELETE FROM session WHERE user = ?1 AND hash <> ?2";
    database.execute(end, (user, hash_key(key))).map(|_| ())
}

fn read(row: &Row) -> rusqlite::Result<Session> {
    Ok(Session {
        id: row.get(0)?,
        client: row.get(1)?,
        created: row.get(2)?,
        used: row.get(3)?,
        current: row.get(4)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{database::tests::Directory, tokens::Role};

    #[test]
    fn users_see_and_end_their_own_sessions() {
        let directory = Directory::new("session-list");
        let database = Database::open(&directory.0).unwrap();
        for user in ["kim", "lou"] {
            database.create_user(user, Role::Operator).unwrap();
        }
        let start = |client| database.create_session("kim", client).unwrap();
        let (first, second) = (start("192.0.2.1"), start("192.0.2.2"));
        let list = database.sessions("kim", &first).unwrap();
        let seen: Vec<_> = list
            .iter()
            .map(|s| (s.client.as_str(), s.current))
            .collect();
        assert_eq!(seen, [("192.0.2.2", false), ("192.0.2.1", true)]);
        assert!(!second.contains(&list[0].id));

        assert!(database.sessions("lou", &first).unwrap().is_empty());
        assert!(!database.end_session_of("lou", &list[0].id).unwrap());
        assert!(database.end_session_of("kim", &list[0].id).unwrap());
        assert!(!database.end_session_of("kim", &list[0].id).unwrap());
        assert!(database.find_session(&second).unwrap().is_none());
        assert!(database.find_session(&first).unwrap().is_some());
    }

    #[test]
    fn too_many_sessions_end_the_oldest_ones() {
        let directory = Directory::new("session-flood");
        let database = Database::open(&directory.0).unwrap();
        for user in ["kim", "lou"] {
            database.create_user(user, Role::Operator).unwrap();
        }
        let start = |user| database.create_session(user, "192.0.2.1").unwrap();
        let other = start("lou");
        let keys: Vec<_> = (0..MOST + 3).map(|_| start("kim")).collect();
        let works = |key: &str| database.find_session(key).unwrap().is_some();
        let working: Vec<_> = keys.iter().map(|key| works(key)).collect();
        assert_eq!(working[..4], [false, false, false, true]);
        assert!(working[3..].iter().all(|works| *works));
        assert_eq!(database.sessions("kim", "").unwrap().len(), 20);
        assert!(works(&other));
    }

    #[test]
    fn sessions_end() {
        let directory = Directory::new("sessions");
        let database = Database::open(&directory.0).unwrap();
        database.create_user("kim", Role::Operator).unwrap();
        let start = || database.create_session("kim", "192.0.2.1").unwrap();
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
