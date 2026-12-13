use rusqlite::Row;

use crate::database::{Database, now};

const PAGE: u16 = 100;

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
    pub fn record(&self, who: &str, action: &str, done: bool, detail: &str) -> Result<(), String> {
        let added = self.connection().execute(
            "INSERT INTO audit (time, who, action, done, detail) VALUES (?1, ?2, ?3, ?4, ?5)",
            (now(), who, action, done, detail),
        );
        added
            .map(|_| ())
            .map_err(|e| format!("cannot write the audit log: {e}"))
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
}
