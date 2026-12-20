use std::{
    collections::BTreeSet,
    hash::{BuildHasher, RandomState},
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use elisx_config::{Acme, Config};
use elisx_proxy::{Challenges, event};
use elisx_tls::{CertifiedKey, Uses, validity};
use tokio::{
    sync::{Mutex, Notify},
    time::{sleep, timeout},
};

use crate::{
    authority::Authority,
    schedule::{self, Period},
    store::Store,
};

/// Sleeping in short steps, because the clock may be set and computers suspend.
const LONGEST_SLEEP: Duration = Duration::from_secs(60);
const PATIENCE: Duration = Duration::from_secs(5 * 60);

/// An automatic certificate as the configuration describes it.
#[derive(Clone, PartialEq)]
pub struct Wanted {
    acme: Acme,
    pub name: String,
    uses: Uses,
}

impl Wanted {
    /// Without those that no site uses.
    pub fn all(config: &Config) -> Vec<Self> {
        let Some(acme) = &config.acme else {
            return Vec::new();
        };
        let automatic = config.certificates.iter().filter(|c| c.acme);
        automatic
            .map(|certificate| Self {
                acme: acme.clone(),
                name: certificate.name.clone(),
                uses: Uses::of(config, certificate),
            })
            .filter(|wanted| !wanted.uses.hosts.is_empty())
            .collect()
    }

    fn hosts(&self) -> Vec<String> {
        let hosts = self.uses.hosts.iter().map(|h| h.to_ascii_lowercase());
        hosts.collect::<BTreeSet<_>>().into_iter().collect()
    }
}

/// Takes care of one certificate.
pub struct Renewal {
    wanted: Wanted,
    store: Store,
    challenges: Challenges,
    /// Tells that there is a new one.
    changed: Arc<Notify>,
    /// Ends a pause.
    look_again: Arc<Notify>,
    turn: Arc<Mutex<()>>,
    /// Where in a suggested window this certificate is renewed, from 0 to 1.
    position: f64,
    failures: u32,
    /// Not even if the authority suggests it.
    not_before: SystemTime,
    next: SystemTime,
}

impl Renewal {
    pub fn new(
        wanted: Wanted,
        challenges: Challenges,
        changed: Arc<Notify>,
        look_again: Arc<Notify>,
        turn: Arc<Mutex<()>>,
    ) -> Self {
        Self {
            store: Store::new(&wanted.acme),
            wanted,
            challenges,
            changed,
            look_again,
            turn,
            position: random_fraction(),
            failures: 0,
            not_before: UNIX_EPOCH,
            next: UNIX_EPOCH,
        }
    }

    pub async fn run(mut self) {
        loop {
            self.attend().await;
            self.pause().await;
        }
    }

    async fn pause(&self) {
        while let Ok(rest) = self.next.duration_since(SystemTime::now()) {
            tokio::select! {
                () = sleep(rest.min(LONGEST_SLEEP)) => {}
                () = self.look_again.notified() => return,
            }
        }
    }

    /// Does what is due now and decides when to look at the certificate again.
    async fn attend(&mut self) {
        let turn = self.turn.clone();
        let _turn = turn.lock().await;
        let result = match timeout(PATIENCE, self.renew_if_due()).await {
            Ok(result) => result,
            Err(_) => Err("the authority took too long".into()),
        };
        match result {
            Ok(next) => {
                self.failures = 0;
                self.next = next;
            }
            Err(message) => {
                self.failures += 1;
                let pause = schedule::pause_after_failure(self.failures);
                self.next = SystemTime::now() + pause;
                let (name, minutes) = (&self.wanted.name, pause.as_secs() / 60);
                event(
                    "certificate failed",
                    format!("{name}: {message}; next attempt in {minutes} minutes"),
                );
            }
        }
    }

    async fn renew_if_due(&mut self) -> Result<SystemTime, String> {
        let Wanted { acme, name, uses } = &self.wanted;
        let authority = Authority::connect(acme, &self.store).await;
        let mut replaces = None;
        let mut is_early = false;

        if let Some((current, validity)) = self.current() {
            let advice = match &authority {
                Ok(authority) => authority.advice(&current).await,
                Err(message) => Err(message.clone()),
            };
            let advice = advice.unwrap_or_else(|message| {
                event("advice failed", format!("{name}: {message}"));
                None
            });
            let window = advice.as_ref().map(|advice| advice.window);
            let due = schedule::renewal_time(validity, window, self.position).max(self.not_before);
            let now = SystemTime::now();
            if now < due {
                let ask_again = advice.map(|advice| advice.ask_again_after);
                return Ok(due.min(schedule::next_check(now, ask_again)));
            }
            is_early = schedule::is_early(validity, now);
            // A failed order may have used up the right to replace.
            if self.failures == 0 {
                replaces = advice.map(|advice| advice.replaces);
            }
        }

        let hosts = self.wanted.hosts();
        let pem = authority?.order(&hosts, replaces, &self.challenges).await?;
        let new = self.store.save_certificate(name, uses, &pem)?;
        event("certificate obtained", name);
        self.changed.notify_one();
        let validity = period(&new);
        self.not_before = match validity {
            Some(validity) if is_early => schedule::next_early_renewal(validity),
            _ => UNIX_EPOCH,
        };
        let pause = validity.map(schedule::pause_after_success);
        Ok(SystemTime::now() + pause.unwrap_or(LONGEST_SLEEP))
    }

    fn current(&self) -> Option<(CertifiedKey, Period)> {
        let current = self
            .store
            .certificate(&self.wanted.name, &self.wanted.uses)?;
        let validity = period(&current)?;
        Some((current, validity))
    }
}

fn period(certificate: &CertifiedKey) -> Option<Period> {
    let (start, end) = validity(certificate)?;
    Some(Period { start, end })
}

/// Good enough to spread renewals, not for secrets.
fn random_fraction() -> f64 {
    let random = RandomState::new().hash_one(0);
    f64::from(u32::try_from(random >> 32).unwrap_or_default()) / f64::from(u32::MAX)
}
