use std::{fmt, str::FromStr};

use rusqlite::{OptionalExtension, Row};

use crate::{
    database::{Database, now},
    secret::{hash_key, new_key},
};

const MINUTE: i64 = 60;
const DAY: i64 = 24 * 3600;
const MOST_DAYS: i64 = 3650;
/// Without another wish. Longer ones get a warning.
pub const RECOMMENDED_DAYS: i64 = 90;

/// Each role may do everything that the ones before it may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Role {
    ReadOnly,
    Operator,
    Administrator,
}

impl Role {
    pub(crate) const ALL: [Self; 3] = [Self::ReadOnly, Self::Operator, Self::Administrator];

    /// What whoever gives an account to somebody should know (ADR-0041).
    pub fn note(self) -> &'static str {
        match self {
            Self::ReadOnly => {
                "sees the whole configuration, also the values of headers for backends, such as keys"
            }
            Self::Operator => "cannot activate configurations, only administrators can",
            Self::Administrator => {
                "can make the server deliver every file that it can read, also private keys"
            }
        }
    }

    pub(crate) fn name(self) -> &'static str {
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

/// A user or a token, and what it may do.
#[derive(Clone)]
pub struct Account {
    pub name: String,
    pub role: Role,
}

/// What is known about a token. The token itself is only shown once.
pub struct Token {
    pub name: String,
    pub role: Role,
    /// Unix time, as well as `used`.
    pub expires: i64,
    /// The last time, exact to a minute.
    pub used: Option<i64>,
}

/// Only the hashes of tokens are stored.
impl Database {
    /// Returns the new token.
    pub fn create_token(&self, name: &str, role: Role, days: i64) -> Result<String, String> {
        self.check_new_name(name)?;
        if !(1..=MOST_DAYS).contains(&days) {
            return Err(format!("a token is valid for 1 to {MOST_DAYS} days"));
        }
        let token = format!("elisx_{}", new_key()?);
        self.connection()
            .execute(
                "INSERT INTO token (name, hash, role, expires) VALUES (?1, ?2, ?3, ?4)",
                (name, hash_key(&token), role.name(), now() + days * DAY),
            )
            .map_err(|e| e.to_string())?;
        Ok(token)
    }

    pub fn tokens(&self) -> Result<Vec<Token>, String> {
        let database = self.connection();
        let list = || {
            let mut query =
                database.prepare("SELECT name, role, expires, used FROM token ORDER BY name")?;
            query
                .query_map((), read)?
                .collect::<rusqlite::Result<Vec<_>>>()
        };
        list().map_err(|e| e.to_string())
    }

    /// Whether there was such a token.
    pub fn delete_token(&self, name: &str) -> Result<bool, String> {
        let deleted = self
            .connection()
            .execute("DELETE FROM token WHERE name = ?1", [name]);
        deleted.map(|n| n > 0).map_err(|e| e.to_string())
    }

    /// The owner of a token, if it is known and has not expired.
    pub fn find_token(&self, token: &str) -> Result<Option<Account>, String> {
        let find = || {
            let database = self.connection();
            let account = database
                .query_row(
                    "SELECT name, role FROM token WHERE hash = ?1 AND expires > ?2",
                    (hash_key(token), now()),
                    read_account,
                )
                .optional()?;
            if account.is_some() {
                // Not with every request, because each change is written to disk.
                database.execute(
                    "UPDATE token SET used = ?2
                     WHERE hash = ?1 AND (used IS NULL OR used < ?2 - ?3)",
                    (hash_key(token), now(), MINUTE),
                )?;
            }
            Ok::<_, rusqlite::Error>(account)
        };
        find().map_err(|e| e.to_string())
    }
}

fn read(row: &Row) -> rusqlite::Result<Token> {
    let Account { name, role } = read_account(row)?;
    Ok(Token {
        name,
        role,
        expires: row.get(2)?,
        used: row.get(3)?,
    })
}

/// The first two columns are the name and the role.
pub(crate) fn read_account(row: &Row) -> rusqlite::Result<Account> {
    let role: String = row.get(1)?;
    Ok(Account {
        name: row.get(0)?,
        role: role.parse().map_err(|_| rusqlite::Error::InvalidQuery)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::tests::Directory;

    #[test]
    fn tokens_work_until_they_expire_or_are_deleted() {
        let directory = Directory::new("tokens");
        let database = Database::open(&directory.0).unwrap();
        let token = database.create_token("ci", Role::Operator, 1).unwrap();
        for (name, days) in [("ci", 1), ("no spaces", 1), ("", 1), ("a", 0), ("a", 3651)] {
            assert!(database.create_token(name, Role::ReadOnly, days).is_err());
        }

        assert_eq!(database.tokens().unwrap()[0].used, None);
        let again = Database::open(&directory.0).unwrap();
        let found = again.find_token(&token).unwrap().unwrap();
        assert_eq!((found.name.as_str(), found.role), ("ci", Role::Operator));
        assert!(again.find_token("elisx_").unwrap().is_none());
        let used = database.tokens().unwrap()[0].used.unwrap();
        assert!((0..MINUTE).contains(&(now() - used)));
        let stored = std::fs::read(directory.0.join("management.db")).unwrap();
        let secret = token.trim_start_matches("elisx_").as_bytes();
        assert!(!stored.windows(secret.len()).any(|part| part == secret));

        let expire = "UPDATE token SET expires = ?1";
        database.connection().execute(expire, [now()]).unwrap();
        assert!(again.find_token(&token).unwrap().is_none());
        assert!(database.delete_token("ci").unwrap());
        assert!(!database.delete_token("ci").unwrap());
    }
}
