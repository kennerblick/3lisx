use std::{collections::HashMap, sync::Arc};

use elisx_config::{Config, HostMap, Protocol, TlsProfile};
use elisx_tls::{covers, load_certificate, server_config, validity};
use tokio_rustls::TlsAcceptor;

use crate::{
    backend::{Clients, Upstream},
    cache::Cache,
    challenges::Challenges,
    files::Files,
    headers::HeaderRules,
    limits::Limits,
    metrics::{CertificateInUse, Configured, Metrics},
    routing::{Action, Route, Routes, Site},
    throttle::Throttle,
};

/// Everything needed to answer requests on one address.
pub struct Listener {
    pub name: String,
    pub tls: Option<TlsAcceptor>,
    pub sites: HostMap<Arc<Site>>,
    pub challenges: Challenges,
    pub metrics: Metrics,
}

impl Listener {
    pub fn scheme(&self) -> &'static str {
        if self.tls.is_some() { "https" } else { "http" }
    }

    /// Certificate authorities only ask over HTTP.
    pub fn challenge_answer(&self, path: &str) -> Option<String> {
        match self.tls {
            Some(_) => None,
            None => self.challenges.get(path),
        }
    }
}

type Upstreams = HashMap<String, Arc<Upstream>>;

/// The listeners of a checked configuration, in its order, and what to look at for
/// the metrics.
pub fn build(
    config: &Config,
    limits: &Limits,
    challenges: &Challenges,
    metrics: &Metrics,
    cache: &Arc<Cache>,
) -> Result<(Vec<Listener>, Configured), String> {
    let clients = Clients::new(limits)?;
    let upstreams = config
        .upstreams
        .iter()
        .map(|u| Ok((u.name.clone(), Upstream::new(u, clients.clone(), limits)?)))
        .collect::<Result<Upstreams, String>>()?;
    let sites = config
        .sites
        .iter()
        .map(|s| site(s, &upstreams, cache).map(Arc::new))
        .collect::<Result<Vec<_>, _>>()?;

    let listeners = config
        .listeners
        .iter()
        .map(|listener| {
            Ok(Listener {
                name: listener.name.clone(),
                tls: match listener.protocol {
                    Protocol::Http => None,
                    Protocol::Https => Some(tls_acceptor(config, listener)?),
                },
                sites: sites_of(config, &listener.name)
                    .flat_map(|(i, s)| s.hosts.iter().map(move |h| (i, h)))
                    .map(|(i, host)| (host.clone(), sites[i].clone()))
                    .collect(),
                challenges: challenges.clone(),
                metrics: metrics.clone(),
            })
        })
        .collect::<Result<_, String>>()?;
    let configured = Configured {
        public: config.health.as_ref().is_some_and(|health| health.metrics),
        upstreams: upstreams.into_values().collect(),
        certificates: config
            .certificates
            .iter()
            .filter_map(|certificate| {
                let loaded = load_certificate(&config.files_of(certificate)?).ok()?;
                let (valid_from, expires) = validity(&loaded)?;
                Some(CertificateInUse {
                    name: certificate.name.clone(),
                    valid_from,
                    expires,
                })
            })
            .collect(),
    };
    Ok((listeners, configured))
}

fn sites_of<'a>(
    config: &'a Config,
    listener: &'a str,
) -> impl Iterator<Item = (usize, &'a elisx_config::Site)> {
    config
        .sites
        .iter()
        .enumerate()
        .filter(move |(_, site)| site.listeners.iter().any(|name| name == listener))
}

fn site(
    site: &elisx_config::Site,
    upstreams: &Upstreams,
    cache: &Arc<Cache>,
) -> Result<Site, String> {
    let in_site = |e: String| format!("site {:?}, {e}", site.hosts);
    let routes = site.routes.iter().map(|route| {
        let action = action(route, upstreams)
            .map_err(|e| in_site(format!("route {:?}: {e}", route.path)))?;
        Ok(Route::new(&route.path, action))
    });
    Ok(Site {
        name: site.hosts.first().cloned().unwrap_or_default(),
        throttle: site.limit.as_ref().map(Throttle::new),
        max_body: site.max_body_bytes(),
        compress_backend: site.compress_backend,
        cache: site.cache.then(|| cache.clone()),
        headers: HeaderRules::new(&site.headers).map_err(in_site)?,
        routes: Routes::new(routes.collect::<Result<_, String>>()?),
    })
}

fn action(route: &elisx_config::Route, upstreams: &Upstreams) -> Result<Action, String> {
    if let Some(root) = &route.root {
        return Ok(Action::Serve(Files::new(root)));
    }
    if let Some(target) = &route.redirect {
        return Ok(Action::Redirect(target.clone()));
    }
    let name = route.upstream.as_deref().unwrap_or_default();
    let upstream = upstreams
        .get(name)
        .ok_or_else(|| format!("unknown upstream {name:?}"))?;
    Ok(Action::Forward(upstream.clone()))
}

fn tls_acceptor(config: &Config, listener: &elisx_config::Listener) -> Result<TlsAcceptor, String> {
    let mut certificates = Vec::new();
    for (_, site) in sites_of(config, &listener.name) {
        let name = site.certificate.as_deref().unwrap_or_default();
        let certificate = config
            .certificates
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("unknown certificate {name:?}"))?;
        let files = config
            .files_of(certificate)
            .ok_or_else(|| format!("incomplete certificate {name:?}"))?;
        let loaded = match load_certificate(&files) {
            Ok(loaded) => Arc::new(loaded),
            // Not obtained yet. Handshakes for these hosts are refused until then.
            Err(_) if certificate.acme => continue,
            Err(message) => return Err(message),
        };
        let hosts = site.hosts.iter();
        certificates.extend(
            hosts
                .filter(|host| !certificate.acme || covers(&loaded, host))
                .map(|host| (host.clone(), loaded.clone())),
        );
    }
    let profile = listener.tls_profile.unwrap_or(TlsProfile::Modern);
    let mut tls = server_config(profile, certificates.into_iter().collect())
        .map_err(|e| format!("listener {:?}: {e}", listener.name))?;
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(tls)))
}
