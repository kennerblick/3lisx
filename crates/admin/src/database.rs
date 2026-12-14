use std::{
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use rusqlite::{Connection, TransactionBehavior};
use time::OffsetDateTime;

use crate::rollback::COMMAND_LINE;

/// Each step leads from one version of the schema to the next. Existing steps must
/// never change, because databases have already been through them.
const STEPS: [&str; 4] = [
    "CREATE TABLE token (
         name TEXT PRIMARY KEY,
         hash BLOB NOT NULL UNIQUE,
         role TEXT NOT NULL,
         expires INTEGER NOT NULL
     ) STRICT",
    "CREATE TABLE audit (
         id INTEGER PRIMARY KEY AUTOINCREMENT,
         time INTEGER NOT NULL,
         who TEXT NOT NULL,
         action TEXT NOT NULL,
         done INTEGER NOT NULL,
         detail TEXT NOT NULL
     ) STRICT",
    "CREATE TABLE user (
         name TEXT PRIMARY KEY,
         role TEXT NOT NULL,
         password TEXT NOT NULL
     ) STRICT;
     CREATE TABLE session (
         hash BLOB PRIMARY KEY,
         user TEXT NOT NULL REFERENCES user ON DELETE CASCADE,
         created INTEGER NOT NULL,
         used INTEGER NOT NULL
     ) STRICT",
    "CREATE TABLE second_factor (
         user TEXT PRIMARY KEY REFERENCES user ON DELETE CASCADE,
         secret TEXT NOT NULL,
         used INTEGER NOT NULL
     ) STRICT;
     CREATE TABLE recovery_code (
         hash BLOB PRIMARY KEY,
         user TEXT NOT NULL REFERENCES second_factor ON DELETE CASCADE
     ) STRICT",
];

/// Users, sessions, tokens and the audit log.
pub struct Database(Mutex<Connection>);

impl Database {
    /// Creates the database if there is none, and brings an older one up to date.
    pub fn open(directory: &Path) -> Result<Self, String> {
        let path = directory.join("management.db");
        let open = || {
            let mut database = Connection::open(&path)?;
            database.busy_timeout(Duration::from_secs(5))?;
            database.pragma_update(None, "foreign_keys", true)?;
            let known = update(&mut database)?;
            Ok::<_, rusqlite::Error>((database, known))
        };
        match open() {
            Ok((database, true)) => Ok(Self(Mutex::new(database))),
            Ok(_) => Err(format!("{path:?} was written by a newer version")),
            Err(e) => Err(format!("cannot open {path:?}: {e}")),
        }
    }

    pub(crate) fn connection(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Users and tokens share their names, so that the audit log is unambiguous.
    pub(crate) fn check_new_name(&self, name: &str) -> Result<(), String> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        if name.is_empty() || name.len() > 64 || !name.chars().all(allowed) {
            return Err("a name has up to 64 letters, digits, '-', '_' or '.'".into());
        }
        let used: bool = self
            .connection()
            .query_row(
                "SELECT ?1 IN (SELECT name FROM token UNION SELECT name FROM user)",
                [name],
                |row| row.get(0),
            )
            .map_err(|e| e.to_string())?;
        if used || name == COMMAND_LINE {
            return Err(format!("the name {name:?} is already used"));
        }
        Ok(())
    }
}

/// Takes the missing steps. Returns whether the schema is known to this build.
fn update(database: &mut Connection) -> rusqlite::Result<bool> {
    let change = database.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version: u16 = change.pragma_query_value(None, "user_version", |row| row.get(0))?;
    for (number, step) in (1u16..).zip(STEPS).skip(version.into()) {
        change.execute_batch(step)?;
        change.pragma_update(None, "user_version", number)?;
    }
    change.commit()?;
    Ok(usize::from(version) <= STEPS.len())
}

/// In Unix time.
pub(crate) fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A directory that disappears after the test.
    pub struct Directory(pub PathBuf);

    impl Directory {
        pub fn new(name: &str) -> Self {
            let name = format!("elisx-{name}-{}", std::process::id());
            let path = std::env::temp_dir().join(name);
            std::fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for Directory {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn older_databases_are_updated_and_newer_ones_refused() {
        let directory = Directory::new("schema");
        let old = Connection::open(directory.0.join("management.db")).unwrap();
        old.execute_batch(STEPS[0]).unwrap();
        old.execute_batch("INSERT INTO token VALUES ('kept', x'00', 'operator', 1)")
            .unwrap();
        old.pragma_update(None, "user_version", 1).unwrap();

        let database = Database::open(&directory.0).unwrap();
        assert_eq!(database.tokens().unwrap()[0].name, "kept");
        assert!(database.entries(None).unwrap().is_empty());
        assert!(Database::open(&directory.0).is_ok());

        old.pragma_update(None, "user_version", 99).unwrap();
        assert!(Database::open(&directory.0).is_err());
    }
}
