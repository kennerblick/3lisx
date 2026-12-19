use rusqlite::Row;

use crate::database::{Database, now};

const PAGE: u16 = 100;
/// Seconds of a year.
const LONGEST: i64 = 365 * 24 * 3600;
const MOST_ENTRIES: i64 = 100_000;

/// One line of the audit log.
pub struct Entry {
    pub id: i64,
    /// Unix time.
    pub time: i64,
    /// Name of the token, or where else the action came from.
    pub who: String,
    pub action: String,
    pub done: bool,
    /// What it led to, or why it was not done.
    pub detail: String,
}

impl Database {
    pub fn record(&self, who: &str, action: &str, done: bool, detail: &str) -> Result<i64, String> {
        let database = self.connection();
        let added = database.execute(
            "INSERT INTO audit (time, who, action, done, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
            (now(), who, action, done, detail),
        );
        added
            .map(|_| database.last_insert_rowid())
            .map_err(|e| format!("cannot write the audit log: {e}"))
    }

    /// Writes that something is about to happen. Returns the number of the entry.
    pub fn begin(&self, who: &str, action: &str) -> Result<i64, String> {
        self.record(who, action, false, "no result yet")
    }

    /// Adds the result to an entry.
    pub fn finish(&self, id: i64, done: bool, detail: &str) -> Result<(), String> {
        let changed = self.connection().execute(
            "UPDATE audit SET done = ?2, detail = ?3 WHERE id = ?1",
            (id, done, detail),
        );
        match changed {
            Ok(1) => Ok(()),
            Ok(_) => Err("the entry of the audit log is gone".into()),
            Err(e) => Err(format!("cannot write the audit log: {e}")),
        }
    }

    /// Removes old entries, and the oldest if there are too many.
    pub fn forget_old_entries(&self) -> Result<(), String> {
        let removed = self.connection().execute(
            "DELETE FROM audit WHERE time < ?1 OR id <= (SELECT max(id) FROM audit) - ?2",
            (now() - LONGEST, MOST_ENTRIES),
        );
        removed.map(|_| ()).map_err(|e| e.to_string())
    }

    /// The newest entries first, only those before an entry if given.
    pub fn entries(&self, before: Option<i64>) -> Result<Vec<Entry>, String> {
        let database = self.connection();
        let entries = || {
            let mut query = database.prepare(
                "SELECT id, time, who, action, done, detail FROM audit
                 WHERE id < ?1 ORDER BY id DESC LIMIT ?2",
            )?;
            query
                .query_map((before.unwrap_or(i64::MAX), PAGE), read)?
                .collect::<rusqlite::Result<_>>()
        };
        entries().map_err(|e| e.to_string())
    }
}

fn read(row: &Row) -> rusqlite::Result<Entry> {
    Ok(Entry {
        id: row.get(0)?,
        time: row.get(1)?,
        who: row.get(2)?,
        action: row.get(3)?,
        done: row.get(4)?,
        detail: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::tests::Directory;

    #[test]
    fn entries_come_in_pages() {
        let directory = Directory::new("audit");
        let database = Database::open(&directory.0).unwrap();
        for i in 0..=PAGE {
            let action = i.to_string();
            database.record("test", &action, true, "").unwrap();
        }
        let newest = database.entries(None).unwrap();
        assert_eq!(newest.len(), usize::from(PAGE));
        assert_eq!(newest[0].action, PAGE.to_string());
        let last = newest.last().unwrap().id;
        let older = database.entries(Some(last)).unwrap();
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].action, "0");
    }

    #[test]
    fn old_entries_are_removed() {
        let directory = Directory::new("audit-old");
        let database = Database::open(&directory.0).unwrap();
        let first = database.begin("kim", "first").unwrap();
        database.begin("kim", "second").unwrap();
        database.forget_old_entries().unwrap();
        database.finish(first, true, "").unwrap();

        let age = "UPDATE audit SET time = time - ?1 WHERE id = ?2";
        database
            .connection()
            .execute(age, (LONGEST + 1, first))
            .unwrap();
        database.forget_old_entries().unwrap();
        assert!(database.finish(first, true, "").is_err());

        let insert = "INSERT INTO audit VALUES (?1, ?2, 'kim', 'much later', 1, '')";
        let add = |id| database.connection().execute(insert, (id, now())).unwrap();
        add(MOST_ENTRIES + 1);
        database.forget_old_entries().unwrap();
        assert_eq!(database.entries(None).unwrap().len(), 2);
        add(MOST_ENTRIES + 2);
        database.forget_old_entries().unwrap();
        let kept = database.entries(None).unwrap();
        assert!(kept.iter().all(|entry| entry.action == "much later"));
    }
}
