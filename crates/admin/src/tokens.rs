use std::{
    fmt,
    path::Path,
    str::FromStr,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use aws_lc_rs::{
    digest::{SHA256, digest},
    rand,
};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior};
use time::OffsetDateTime;

const SCHEMA: i64 = 1;
const DAY: i64 = 24 * 3600;
const MOST_DAYS: i64 = 3650;

/// Each role may do everything that the ones before it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    ReadOnly,
    Operator,
    Administrator,
}

impl Role {
    const ALL: [Self; 3] = [Self::ReadOnly, Self::Operator, Self::Administrator];

    fn name(self) -> &'static str {
        match self {
            Self::ReadOnly => "read-only",
            Self::Operator => "operator",
            Self::Administrator => "administrator",
        }
    }
}

impl fmt::Display for Role {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

impl FromStr for Role {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let role = Self::ALL.into_iter().find(|role| role.name() == text);
        role.ok_or_else(|| format!("unknown role {text:?}"))
    }
}

/// What is known about a token. The token itself is only shown once.
pub struct Token {
    pub name: String,
    pub role: Role,
    /// Unix time.
    pub expires: i64,
}

/// The tokens that give access to the API. Only their hashes are stored. They are
/// long and random, so a slow hash would not make them safer.
pub struct Tokens(Mutex<Connection>);

impl Tokens {
    /// Creates the database if there is none.
    pub fn open(directory: &Path) -> Result<Self, String> {
        let path = directory.join("management.db");
        let open = || {
            let mut database = Connection::open(&path)?;
            database.busy_timeout(Duration::from_secs(5))?;
            let schema = create_tables(&mut database)?;
            Ok::<_, rusqlite::Error>((database, schema))
        };
        match open() {
            Ok((database, SCHEMA)) => Ok(Self(Mutex::new(database))),
            Ok(_) => Err(format!("{path:?} was written by a newer version")),
            Err(e) => Err(format!("cannot open {path:?}: {e}")),
        }
    }

    /// Returns the new token.
    pub fn create(&self, name: &str, role: Role, days: i64) -> Result<String, String> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        if name.is_empty() || name.len() > 64 || !name.chars().all(allowed) {
            return Err("a name has up to 64 letters, digits, '-', '_' or '.'".into());
        }
        if !(1..=MOST_DAYS).contains(&days) {
            return Err(format!("a token is valid for 1 to {MOST_DAYS} days"));
        }
        let mut secret = [0; 32];
        rand::fill(&mut secret).map_err(|e| e.to_string())?;
        let secret = secret.iter().map(|byte| format!("{byte:02x}"));
        let token = format!("elisx_{}", secret.collect::<String>());
        let added = self.database().execute(
            "INSERT INTO token (name, hash, role, expires) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (name) DO NOTHING",
            (name, hash(&token), role.name(), now() + days * DAY),
        );
        match added.map_err(|e| e.to_string())? {
            0 => Err(format!("there is already a token {name:?}")),
            _ => Ok(token),
        }
    }

    pub fn list(&self) -> Result<Vec<Token>, String> {
        let database = self.database();
        let list = || {
            let mut query =
                database.prepare("SELECT name, role, expires FROM token ORDER BY name")?;
            query
                .query_map((), read)?
                .collect::<rusqlite::Result<Vec<_>>>()
        };
        list().map_err(|e| e.to_string())
    }

    /// Whether there was such a token.
    pub fn delete(&self, name: &str) -> Result<bool, String> {
        let deleted = self
            .database()
            .execute("DELETE FROM token WHERE name = ?1", [name]);
        deleted.map(|n| n > 0).map_err(|e| e.to_string())
    }

    /// The entry of a token, if it is known and has not expired.
    pub fn find(&self, token: &str) -> Result<Option<Token>, String> {
        self.database()
            .query_row(
                "SELECT name, role, expires FROM token WHERE hash = ?1 AND expires > ?2",
                (hash(token), now()),
                read,
            )
            .optional()
            .map_err(|e| e.to_string())
    }

    fn database(&self) -> MutexGuard<'_, Connection> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Returns the version of the schema.
fn create_tables(database: &mut Connection) -> rusqlite::Result<i64> {
    let version = |c: &Connection| c.pragma_query_value(None, "user_version", |row| row.get(0));
    let change = database.transaction_with_behavior(TransactionBehavior::Immediate)?;
    if version(&change)? == 0 {
        change.execute_batch(
            "CREATE TABLE token (
                 name TEXT PRIMARY KEY,
                 hash BLOB NOT NULL UNIQUE,
                 role TEXT NOT NULL,
                 expires INTEGER NOT NULL
             ) STRICT",
        )?;
        change.pragma_update(None, "user_version", SCHEMA)?;
    }
    change.commit()?;
    version(database)
}

fn read(row: &Row) -> rusqlite::Result<Token> {
    let role: String = row.get(1)?;
    Ok(Token {
        name: row.get(0)?,
        role: role.parse().map_err(|_| rusqlite::Error::InvalidQuery)?,
        expires: row.get(2)?,
    })
}

fn now() -> i64 {
    OffsetDateTime::now_utc().unix_timestamp()
}

fn hash(token: &str) -> Vec<u8> {
    digest(&SHA256, token.as_bytes()).as_ref().into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_work_until_they_expire_or_are_deleted() {
        let directory = std::env::temp_dir().join(format!("elisx-tokens-{}", std::process::id()));
        std::fs::create_dir(&directory).unwrap();
        let tokens = Tokens::open(&directory).unwrap();
        let token = tokens.create("ci", Role::Operator, 1).unwrap();
        for (name, days) in [("ci", 1), ("no spaces", 1), ("", 1), ("a", 0), ("a", 3651)] {
            assert!(tokens.create(name, Role::ReadOnly, days).is_err());
        }

        let again = Tokens::open(&directory).unwrap();
        let found = again.find(&token).unwrap().unwrap();
        assert_eq!((found.name.as_str(), found.role), ("ci", Role::Operator));
        assert!(again.find("elisx_").unwrap().is_none());
        let stored = std::fs::read(directory.join("management.db")).unwrap();
        let secret = token.trim_start_matches("elisx_").as_bytes();
        assert!(!stored.windows(secret.len()).any(|part| part == secret));

        let expire = "UPDATE token SET expires = ?1";
        tokens.database().execute(expire, [now()]).unwrap();
        assert!(again.find(&token).unwrap().is_none());
        assert!(tokens.delete("ci").unwrap());
        assert!(!tokens.delete("ci").unwrap());

        let newer = SCHEMA + 1;
        let change = tokens.database().pragma_update(None, "user_version", newer);
        change.unwrap();
        assert!(Tokens::open(&directory).is_err());
        std::fs::remove_dir_all(directory).unwrap();
    }
}
