use std::{
    fs, io,
    path::Path,
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use elisx_config::{check_directory, check_private, create_file};
use elisx_control::COMMAND_LINE;
use rusqlite::{Connection, TransactionBehavior};
use time::OffsetDateTime;

pub const LONGEST_NAME: usize = 64;

/// Each step leads from one version of the schema to the next. Existing steps must
/// never change, because databases have already been through them.
const STEPS: [&str; 5] = [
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
    // The last code may have been the one of the next period.
    "ALTER TABLE token ADD COLUMN used INTEGER;
     ALTER TABLE session ADD COLUMN client TEXT NOT NULL DEFAULT '';
     CREATE TABLE used_code (
         user TEXT NOT NULL REFERENCES second_factor ON DELETE CASCADE,
         period INTEGER NOT NULL,
         PRIMARY KEY (user, period)
     ) STRICT;
     INSERT INTO used_code
         SELECT user, used - back FROM second_factor,
         (SELECT 0 AS back UNION SELECT 1 UNION SELECT 2);
     ALTER TABLE second_factor DROP COLUMN used",
];

/// Users, sessions, tokens and the audit log.
pub struct Database(Mutex<Connection>);

impl Database {
    /// Creates the database if there is none, and brings an older one up to date. It contains
    /// secrets, so nobody else may have access.
    pub fn open(directory: &Path) -> Result<Self, String> {
        check_directory(directory, 0o077)?;
        let path = directory.join("management.db");
        make_private(&path).map_err(|e| format!("cannot use {path:?}: {e}"))?;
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
        if name.is_empty() || name.len() > LONGEST_NAME || !name.chars().all(allowed) {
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

/// Earlier versions left the rights to the user who created the file. Nobody could read it,
/// because the directory is private.
fn make_private(path: &Path) -> io::Result<()> {
    create_file(path, b"", 0o600)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;

        let meta = fs::symlink_metadata(path)?;
        if meta.is_file() && meta.permissions().mode() & 0o077 != 0 {
            fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
            // Commands print their result to stdout.
            eprintln!(
                "warning: {}: other users had access to it, corrected",
                path.display()
            );
        }
    }
    check_private(path).map(|_| ())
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
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
            builder.create(&path).unwrap();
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

    #[test]
    fn codes_stay_used_after_an_update() {
        let directory = Directory::new("schema-codes");
        let old = Connection::open(directory.0.join("management.db")).unwrap();
        for step in &STEPS[..4] {
            old.execute_batch(step).unwrap();
        }
        old.execute_batch(
            "INSERT INTO user VALUES ('kim', 'operator', '');
             INSERT INTO second_factor VALUES ('kim', '', 7)",
        )
        .unwrap();
        old.pragma_update(None, "user_version", 4).unwrap();

        let database = Database::open(&directory.0).unwrap();
        let database = database.connection();
        let mut query = database
            .prepare("SELECT period FROM used_code ORDER BY period")
            .unwrap();
        let used = query.query_map((), |row| row.get(0)).unwrap();
        assert_eq!(
            used.collect::<rusqlite::Result<Vec<i64>>>().unwrap(),
            [5, 6, 7]
        );
    }

    #[cfg(unix)]
    #[test]
    fn nobody_else_can_read_it() {
        use std::os::unix::fs::{PermissionsExt, symlink};

        let directory = Directory::new("private");
        let file = directory.0.join("management.db");
        let allow = |path: &Path, mode| {
            fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
        };
        let mode = || fs::metadata(&file).unwrap().permissions().mode() & 0o777;
        Database::open(&directory.0).unwrap();
        assert_eq!(mode(), 0o600);
        allow(&file, 0o644);
        Database::open(&directory.0).unwrap();
        assert_eq!(mode(), 0o600);

        for mode in [0o755, 0o750, 0o701] {
            allow(&directory.0, mode);
            let error = Database::open(&directory.0).err().unwrap();
            assert!(error.contains("accessible to other users"), "{error}");
        }
        allow(&directory.0, 0o700);
        let elsewhere = directory.0.join("elsewhere.db");
        fs::rename(&file, &elsewhere).unwrap();
        symlink(&elsewhere, &file).unwrap();
        assert!(Database::open(&directory.0).is_err());
    }
}
