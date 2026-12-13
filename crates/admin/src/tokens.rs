use std::{fmt, str::FromStr};

use aws_lc_rs::{
    digest::{SHA256, digest},
    rand,
};
use rusqlite::{OptionalExtension, Row};

use crate::database::{Database, now};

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
    pub(crate) const ALL: [Self; 3] = [Self::ReadOnly, Self::Operator, Self::Administrator];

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

/// Only the hashes of tokens are stored. Tokens are long and random, so a slow hash
/// would not make them safer.
impl Database {
    /// Returns the new token.
    pub fn create_token(&self, name: &str, role: Role, days: i64) -> Result<String, String> {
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
        let added = self.connection().execute(
            "INSERT INTO token (name, hash, role, expires) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (name) DO NOTHING",
            (name, hash(&token), role.name(), now() + days * DAY),
        );
        match added.map_err(|e| e.to_string())? {
            0 => Err(format!("there is already a token {name:?}")),
            _ => Ok(token),
        }
    }

    pub fn tokens(&self) -> Result<Vec<Token>, String> {
        let database = self.connection();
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
    pub fn delete_token(&self, name: &str) -> Result<bool, String> {
        let deleted = self
            .connection()
            .execute("DELETE FROM token WHERE name = ?1", [name]);
        deleted.map(|n| n > 0).map_err(|e| e.to_string())
    }

    /// The entry of a token, if it is known and has not expired.
    pub fn find_token(&self, token: &str) -> Result<Option<Token>, String> {
        self.connection()
            .query_row(
                "SELECT name, role, expires FROM token WHERE hash = ?1 AND expires > ?2",
                (hash(token), now()),
                read,
            )
            .optional()
            .map_err(|e| e.to_string())
    }
}

fn read(row: &Row) -> rusqlite::Result<Token> {
    let role: String = row.get(1)?;
    Ok(Token {
        name: row.get(0)?,
        role: role.parse().map_err(|_| rusqlite::Error::InvalidQuery)?,
        expires: row.get(2)?,
    })
}

fn hash(token: &str) -> Vec<u8> {
    digest(&SHA256, token.as_bytes()).as_ref().into()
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

        let again = Database::open(&directory.0).unwrap();
        let found = again.find_token(&token).unwrap().unwrap();
        assert_eq!((found.name.as_str(), found.role), ("ci", Role::Operator));
        assert!(again.find_token("elisx_").unwrap().is_none());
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
