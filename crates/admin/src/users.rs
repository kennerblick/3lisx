use argon2::{
    Argon2,
    password_hash::{PasswordHasher, PasswordVerifier, phc::PasswordHash},
};
use rusqlite::OptionalExtension;

use crate::{
    database::Database,
    secret::new_password,
    tokens::{Account, Role, read_account},
};

pub const SHORTEST_PASSWORD: usize = 12;
pub const LONGEST_PASSWORD: usize = 1000;

/// People who log in with a password.
impl Database {
    /// Returns the first password.
    pub fn create_user(&self, name: &str, role: Role) -> Result<String, String> {
        self.check_new_name(name)?;
        let password = new_password()?;
        let hash = hash(&password)?;
        self.connection()
            .execute(
                "INSERT INTO user (name, role, password) VALUES (?1, ?2, ?3)",
                (name, role.name(), hash),
            )
            .map_err(|e| e.to_string())?;
        Ok(password)
    }

    pub fn users(&self) -> Result<Vec<Account>, String> {
        let database = self.connection();
        let list = || {
            let mut query = database.prepare("SELECT name, role FROM user ORDER BY name")?;
            query
                .query_map((), read_account)?
                .collect::<rusqlite::Result<_>>()
        };
        list().map_err(|e| e.to_string())
    }

    pub fn has_user(&self, name: &str) -> Result<bool, String> {
        let find = "SELECT ?1 IN (SELECT name FROM user)";
        let database = self.connection();
        let found = database.query_row(find, [name], |row| row.get(0));
        found.map_err(|e| e.to_string())
    }

    /// Whether there was such a user. Also ends all sessions.
    pub fn delete_user(&self, name: &str) -> Result<bool, String> {
        let deleted = self
            .connection()
            .execute("DELETE FROM user WHERE name = ?1", [name]);
        deleted.map(|n| n > 0).map_err(|e| e.to_string())
    }

    /// Returns a new password and ends all sessions. `None` if there is no such user.
    pub fn reset_password(&self, name: &str) -> Result<Option<String>, String> {
        let password = new_password()?;
        Ok(self.set_password(name, &password)?.then_some(password))
    }

    /// Whether there is such a user. Ends all sessions. Slow on purpose.
    pub fn set_password(&self, name: &str, password: &str) -> Result<bool, String> {
        let hash = hash(password)?;
        let change = || {
            let mut database = self.connection();
            let change = database.transaction()?;
            let changed = change.execute(
                "UPDATE user SET password = ?2 WHERE name = ?1",
                (name, hash),
            )?;
            change.execute("DELETE FROM session WHERE user = ?1", [name])?;
            change.commit()?;
            Ok::<_, rusqlite::Error>(changed > 0)
        };
        change().map_err(|e| e.to_string())
    }

    /// Slow on purpose, and for unknown names as well, so that nobody learns which ones
    /// exist.
    pub fn check_password(&self, name: &str, password: &str) -> Result<bool, String> {
        let stored: Option<String> = self
            .connection()
            .query_row("SELECT password FROM user WHERE name = ?1", [name], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|e| e.to_string())?;
        let Some(stored) = stored else {
            hash(password)?;
            return Ok(false);
        };
        let stored = PasswordHash::new(&stored).map_err(|e| e.to_string())?;
        let result = Argon2::default().verify_password(password.as_bytes(), &stored);
        Ok(result.is_ok())
    }
}

fn hash(password: &str) -> Result<String, String> {
    let hash = Argon2::default().hash_password(password.as_bytes());
    hash.map(|hash| hash.to_string()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::tests::Directory;

    #[test]
    fn users_have_names_and_passwords() {
        let directory = Directory::new("users");
        let database = Database::open(&directory.0).unwrap();
        database.create_token("ci", Role::ReadOnly, 1).unwrap();
        let first = database.create_user("kim", Role::Operator).unwrap();
        for used in ["kim", "ci", "a b", "command-line"] {
            assert!(
                database.create_user(used, Role::ReadOnly).is_err(),
                "{used}"
            );
        }
        assert!(database.create_token("kim", Role::ReadOnly, 1).is_err());

        assert!(database.check_password("kim", &first).unwrap());
        assert!(!database.check_password("kim", &first[1..]).unwrap());
        assert!(!database.check_password("ci", &first).unwrap());
        let second = database.reset_password("kim").unwrap().unwrap();
        assert!(!database.check_password("kim", &first).unwrap());
        assert!(database.check_password("kim", &second).unwrap());
        assert!(database.reset_password("nobody").unwrap().is_none());

        let stored: String = database
            .connection()
            .query_row("SELECT password FROM user", (), |row| row.get(0))
            .unwrap();
        assert!(
            stored.starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
            "{stored}"
        );
    }
}
