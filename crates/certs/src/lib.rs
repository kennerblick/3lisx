//! Obtains and renews certificates (ADR-0011 to 0013).
//!
//! `renewal` decides for each certificate what to do next. It uses `schedule` for
//! the right time, `authority` to talk to the certificate authority and `store`
//! for the files.

mod authority;
mod renewal;
mod schedule;
mod store;

use std::{collections::HashMap, sync::Arc, time::Duration};

use elisx_config::Config;
use elisx_proxy::Challenges;
use tokio::{
    sync::{Mutex, Notify},
    task::JoinSet,
    time::sleep,
};

use self::{
    renewal::{Renewal, Wanted},
    store::Store,
};

const REMINDER: Duration = Duration::from_secs(60);

/// Keeps the automatic certificates of a configuration up to date in the
/// background, until it is dropped.
#[derive(Default)]
pub struct Certificates {
    changed: Arc<Notify>,
    /// Held while one of them is obtained, so that this happens one after the other.
    turn: Arc<Mutex<()>>,
    tasks: HashMap<String, Task>,
    reminder: JoinSet<()>,
}

/// Takes care of one certificate until it is dropped.
struct Task {
    wanted: Wanted,
    look_again: Arc<Notify>,
    _running: JoinSet<()>,
}

impl Certificates {
    /// Creates the storage, if the configuration needs it.
    pub fn prepare(config: &Config) -> Result<(), String> {
        match &config.acme {
            Some(acme) => Store::new(acme).create(),
            None => Ok(()),
        }
    }

    /// Takes care of this configuration from now on and forgets the previous one. What has
    /// not changed goes on, so that a running order is not lost, and looks at its
    /// certificate soon. Must be called inside a Tokio runtime.
    pub fn manage(&mut self, config: &Config, challenges: &Challenges) {
        let mut old = std::mem::take(&mut self.tasks);
        for wanted in Wanted::all(config) {
            let task = match old.remove(&wanted.name) {
                Some(task) if task.wanted == wanted => {
                    task.look_again.notify_one();
                    task
                }
                _ => self.start(wanted, challenges),
            };
            self.tasks.insert(task.wanted.name.clone(), task);
        }
    }

    fn start(&self, wanted: Wanted, challenges: &Challenges) -> Task {
        let look_again = Arc::new(Notify::new());
        let renewal = Renewal::new(
            wanted.clone(),
            challenges.clone(),
            self.changed.clone(),
            look_again.clone(),
            self.turn.clone(),
        );
        let mut running = JoinSet::new();
        running.spawn(renewal.run());
        Task {
            wanted,
            look_again,
            _running: running,
        }
    }

    /// Completes when a new certificate has been stored and waits for activation.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    /// Makes [`Certificates::changed`] complete again after a minute.
    pub fn remind(&mut self) {
        let changed = self.changed.clone();
        self.reminder.spawn(async move {
            sleep(REMINDER).await;
            changed.notify_one();
        });
    }
}
