use std::{
    collections::BTreeSet,
    hash::{BuildHasher, RandomState},
    sync::Arc,
    time::{Duration, SystemTime},
};

use elisx_config::{Acme, Certificate, Config};
use elisx_proxy::{Challenges, event};
use elisx_tls::{CertifiedKey, validity};
use tokio::{
    sync::Notify,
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

/// Takes care of all automatic certificates, one after the other.
pub struct Renewal {
    acme: Acme,
    store: Store,
    challenges: Challenges,
    changed: Arc<Notify>,
    certificates: Vec<Managed>,
}

struct Managed {
    name: String,
    hosts: Vec<String>,
    /// Where in a suggested window this certificate is renewed, from 0 to 1.
    position: f64,
    failures: u32,
    next: SystemTime,
}

impl Managed {
    fn new(config: &Config, certificate: &Certificate) -> Option<Self> {
        let hosts: BTreeSet<_> = config
            .hosts_of(certificate)
            .map(str::to_ascii_lowercase)
            .collect();
        (!hosts.is_empty()).then(|| Self {
            name: certificate.name.clone(),
            hosts: hosts.into_iter().collect(),
            position: random_fraction(),
            failures: 0,
            next: SystemTime::now(),
        })
    }
}

impl Renewal {
    /// `None` if there is nothing to take care of.
    pub fn new(config: &Config, challenges: Challenges, changed: Arc<Notify>) -> Option<Self> {
        let acme = config.acme.clone()?;
        let automatic = config.certificates.iter().filter(|c| c.acme);
        let certificates: Vec<_> = automatic.filter_map(|c| Managed::new(config, c)).collect();
        (!certificates.is_empty()).then(|| Self {
            store: Store::new(&acme),
            acme,
            challenges,
            changed,
            certificates,
        })
    }

    pub async fn run(mut self) {
        let mut certificates = std::mem::take(&mut self.certificates);
        loop {
            for certificate in &mut certificates {
                if certificate.next <= SystemTime::now() {
                    self.attend_to(certificate).await;
                }
            }
            sleep(time_until_next(&certificates)).await;
        }
    }

    /// Does what is due now and decides when to look at the certificate again.
    async fn attend_to(&self, certificate: &mut Managed) {
        let result = match timeout(PATIENCE, self.renew_if_due(certificate)).await {
            Ok(result) => result,
            Err(_) => Err("the authority took too long".into()),
        };
        match result {
            Ok(next) => {
                certificate.failures = 0;
                certificate.next = next;
            }
            Err(message) => {
                certificate.failures += 1;
                let pause = schedule::pause_after_failure(certificate.failures);
                certificate.next = SystemTime::now() + pause;
                let (name, minutes) = (&certificate.name, pause.as_secs() / 60);
                event(
                    "certificate failed",
                    format!("{name}: {message}; next attempt in {minutes} minutes"),
                );
            }
        }
    }

    async fn renew_if_due(&self, certificate: &Managed) -> Result<SystemTime, String> {
        let Managed { name, hosts, .. } = certificate;
        let authority = Authority::connect(&self.acme, &self.store).await;
        let mut replaces = None;

        if let Some((current, validity)) = self.current(certificate) {
            let advice = match &authority {
                Ok(authority) => authority.advice(&current).await,
                Err(_) => None,
            };
            let window = advice.as_ref().map(|advice| advice.window);
            let due = schedule::renewal_time(validity, window, certificate.position);
            let now = SystemTime::now();
            if now < due {
                let ask_again = advice.map(|advice| advice.ask_again_after);
                return Ok(due.min(schedule::next_check(now, ask_again)));
            }
            // A failed order may have used up the right to replace.
            if certificate.failures == 0 {
                replaces = advice.map(|advice| advice.replaces);
            }
        }

        let pem = authority?.order(hosts, replaces, &self.challenges).await?;
        let new = self.store.save_certificate(name, hosts, &pem)?;
        event("certificate obtained", name);
        self.changed.notify_one();
        let pause = period(&new).map(schedule::pause_after_success);
        Ok(SystemTime::now() + pause.unwrap_or(LONGEST_SLEEP))
    }

    fn current(&self, certificate: &Managed) -> Option<(CertifiedKey, Period)> {
        let current = self
            .store
            .certificate(&certificate.name, &certificate.hosts)?;
        let validity = period(&current)?;
        Some((current, validity))
    }
}

fn period(certificate: &CertifiedKey) -> Option<Period> {
    let (start, end) = validity(certificate)?;
    Some(Period { start, end })
}

fn time_until_next(certificates: &[Managed]) -> Duration {
    let next = certificates
        .iter()
        .map(|certificate| certificate.next)
        .min();
    let now = SystemTime::now();
    next.map_or(LONGEST_SLEEP, |next| {
        next.duration_since(now).unwrap_or_default()
    })
    .min(LONGEST_SLEEP)
}

/// Good enough to spread renewals, not for secrets.
fn random_fraction() -> f64 {
    let random = RandomState::new().hash_one(0);
    f64::from(u32::try_from(random >> 32).unwrap_or_default()) / f64::from(u32::MAX)
}
