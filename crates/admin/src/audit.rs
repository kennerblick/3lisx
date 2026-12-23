use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use elisx_proxy::event;

use crate::{database::Database, problem::Problem};

/// For each account in an hour, apart from changes.
const MOST: u32 = 100;
const PERIOD: Duration = Duration::from_secs(3600);

/// Decides what gets into the audit log (ADR-0046). The log of the process gets everything else
/// as well, but refusals beyond the limit are only counted there, too.
pub struct Audit {
    database: Arc<Database>,
    accounts: Mutex<HashMap<String, Recent>>,
}

struct Recent {
    since: Instant,
    written: u32,
    omitted: u32,
}

/// A change whose result is not known yet.
pub struct Change {
    database: Arc<Database>,
    id: i64,
    who: String,
    action: String,
}

impl Audit {
    pub fn new(database: Arc<Database>) -> Self {
        Self {
            database,
            accounts: Mutex::default(),
        }
    }

    /// For everything that does no harm without an entry. Too many of one account are only
    /// counted, otherwise it could fill the disk.
    pub fn record(&self, who: &str, action: &str, done: bool, detail: &str) {
        let has_room = self.has_room(who);
        if has_room || done {
            log(who, action, done, detail);
        }
        if has_room {
            self.write(who, action, done, detail);
        }
    }

    /// Nothing may change without an entry.
    pub fn begin(&self, who: &str, action: &str) -> Result<Change, Problem> {
        let id = self.database.begin(who, action);
        Ok(Change {
            database: self.database.clone(),
            id: id.map_err(Problem::internal)?,
            who: who.into(),
            action: action.into(),
        })
    }

    /// Writes how many entries are missing, and removes old ones.
    pub fn tidy(&self) {
        let is_over = |_: &String, recent: &mut Recent| recent.since.elapsed() >= PERIOD;
        let over = self.lock().extract_if(is_over).collect();
        self.write_omitted(over);
        if let Err(message) = self.database.forget_old_entries() {
            event("audit log not shortened", message);
        }
    }

    /// Before the process ends.
    pub fn close(&self) {
        let all = self.lock().drain().collect();
        self.write_omitted(all);
    }

    fn write_omitted(&self, accounts: Vec<(String, Recent)>) {
        for (who, Recent { omitted, .. }) in accounts {
            if omitted > 0 {
                let detail = format!("{omitted} in an hour, refusals among them only counted");
                log(&who, "further requests", true, &detail);
                self.write(&who, "further requests", true, &detail);
            }
        }
    }

    fn has_room(&self, who: &str) -> bool {
        let mut accounts = self.lock();
        let recent = accounts.entry(who.into()).or_insert_with(|| Recent {
            since: Instant::now(),
            written: 0,
            omitted: 0,
        });
        if recent.written < MOST {
            recent.written += 1;
            return true;
        }
        recent.omitted = recent.omitted.saturating_add(1);
        false
    }

    fn write(&self, who: &str, action: &str, done: bool, detail: &str) {
        if let Err(message) = self.database.record(who, action, done, detail) {
            event("audit log not written", message);
        }
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<String, Recent>> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Change {
    /// The entry exists already, so a failure here only hides the result.
    pub fn finish<T>(self, result: &Result<T, Problem>, detail: &str) {
        let (done, detail) = match result {
            Ok(_) => (true, detail),
            Err(problem) => (false, problem.detail.as_str()),
        };
        log(&self.who, &self.action, done, detail);
        if let Err(message) = self.database.finish(self.id, done, detail) {
            event("audit log not written", message);
        }
    }
}

fn log(who: &str, action: &str, done: bool, detail: &str) {
    let kind = if done { "done" } else { "refused" };
    event(kind, format!("{who}: {action}: {detail}"));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::database::tests::Directory;

    #[test]
    fn one_account_cannot_fill_the_disk() {
        let directory = Directory::new("audit-flood");
        let database = Arc::new(Database::open(&directory.0).unwrap());
        let audit = Audit::new(database.clone());
        for i in 0..1000 {
            audit.record("reader", &format!("PUT /sites/{i}"), false, "no");
        }
        audit.record("kim", "GET /config", true, "");
        let change = audit.begin("reader", "change").ok().unwrap();
        change.finish(&Ok(()), "");
        let entries = || -> u32 {
            let count = "SELECT count(*) FROM audit";
            let database = database.connection();
            database.query_row(count, (), |row| row.get(0)).unwrap()
        };
        assert_eq!(entries(), MOST + 2);

        audit.tidy();
        assert_eq!(entries(), MOST + 2, "the hour is not over");
        let long_ago = Instant::now().checked_sub(PERIOD).unwrap();
        for recent in audit.lock().values_mut() {
            recent.since = long_ago;
        }
        audit.tidy();
        let newest = &database.entries(None).unwrap()[0];
        assert_eq!(newest.who, "reader");
        assert!(newest.detail.starts_with("900 in an hour"));
        audit.record("reader", "again", false, "");
        audit.close();
        assert_eq!(entries(), MOST + 4);
    }
}
