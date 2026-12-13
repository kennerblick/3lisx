//! Obtains and renews certificates (ADR-0011 to 0013).
//!
//! `renewal` decides for each certificate what to do next. It uses `schedule` for
//! the right time, `authority` to talk to the certificate authority and `store`
//! for the files.

mod authority;
mod renewal;
mod schedule;
mod store;

use std::{sync::Arc, time::Duration};

use elisx_config::Config;
use elisx_proxy::Challenges;
use tokio::{sync::Notify, task::JoinSet, time::sleep};

use self::{renewal::Renewal, store::Store};

const REMINDER: Duration = Duration::from_secs(60);

/// Keeps the automatic certificates of a configuration up to date in the
/// background, until it is dropped.
#[derive(Default)]
pub struct Certificates {
    changed: Arc<Notify>,
    tasks: JoinSet<()>,
}

impl Certificates {
    /// Creates the storage, if the configuration needs it.
    pub fn prepare(config: &Config) -> Result<(), String> {
        match &config.acme {
            Some(acme) => Store::new(acme).create(),
            None => Ok(()),
        }
    }

    /// Takes care of this configuration from now on and forgets the previous one.
    /// Must be called inside a Tokio runtime.
    pub fn manage(&mut self, config: &Config, challenges: &Challenges) {
        self.tasks = JoinSet::new();
        if let Some(renewal) = Renewal::new(config, challenges.clone(), self.changed.clone()) {
            self.tasks.spawn(renewal.run());
        }
    }

    /// Completes when a new certificate has been stored and waits for activation.
    pub async fn changed(&self) {
        self.changed.notified().await;
    }

    /// Makes [`Certificates::changed`] complete again after a minute.
    pub fn remind(&mut self) {
        let changed = self.changed.clone();
        self.tasks.spawn(async move {
            sleep(REMINDER).await;
            changed.notify_one();
        });
    }
}
