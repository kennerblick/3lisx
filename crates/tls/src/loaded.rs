use std::{collections::HashMap, sync::Arc, time::SystemTime};

use elisx_config::{Config, Problem};
use rustls::sign::CertifiedKey;

use rustls::RootCertStore;

use crate::{Trust, Uses, acme_roots, check::check_some, check_certificate, system_roots};

/// The certificates of a configuration by name, as they were when they were checked. Their
/// files are not read again, so nobody can exchange them between the check and the use.
#[derive(Clone, Default)]
pub struct LoadedCertificates(HashMap<String, Loaded>);

#[derive(Clone)]
pub(crate) struct Loaded {
    pub certificate: Arc<CertifiedKey>,
    /// False for an automatic certificate that has expired, for example.
    pub is_usable: bool,
}

impl LoadedCertificates {
    pub(crate) fn insert(&mut self, name: &str, loaded: Loaded) {
        self.0.insert(name.into(), loaded);
    }

    /// Also one that must not be used.
    pub fn get(&self, name: &str) -> Option<&Arc<CertifiedKey>> {
        self.0.get(name).map(|loaded| &loaded.certificate)
    }

    /// Only one that has passed the checks.
    pub fn usable(&self, name: &str) -> Option<&Arc<CertifiedKey>> {
        let loaded = self.0.get(name)?;
        loaded.is_usable.then_some(&loaded.certificate)
    }

    /// Reads the automatic certificates again. One with errors does not replace its
    /// predecessor. All others stay, because only a person decides when they change.
    pub fn renewed(&self, config: &Config) -> (Self, Vec<Problem>) {
        let now = SystemTime::now();
        let (fresh, problems) = check_some(config, |c| c.acme, &system_roots(), now);
        let roots = config.acme.as_ref().and_then(|acme| acme_roots(acme).ok());
        let roots = roots.unwrap_or_else(RootCertStore::empty);
        let mut result = self.clone();
        for certificate in config.certificates.iter().filter(|c| c.acme) {
            let name = &certificate.name;
            let Some(new) = fresh.0.get(name) else {
                continue;
            };
            let uses = Uses::of(config, certificate);
            let is_flawless =
                check_certificate(&new.certificate, &uses, Trust::Required(&roots), now).is_ok();
            if is_flawless || self.usable(name).is_none() {
                result.insert(name, new.clone());
            }
        }
        (result, problems)
    }
}
