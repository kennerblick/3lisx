use std::{collections::HashMap, sync::Arc};

use elisx_config::{Config, HostMap, Protocol, TlsProfile};
use elisx_tls::{load_certificate, server_config};
use tokio_rustls::TlsAcceptor;

use crate::{
    backend::{self, Upstream},
    limits::Limits,
    routing::{Action, Route, Site},
};

/// Everything needed to answer requests on one address.
pub struct Listener {
    pub name: String,
    pub tls: Option<TlsAcceptor>,
    pub sites: HostMap<Arc<Site>>,
}

impl Listener {
    pub fn scheme(&self) -> &'static str {
        if self.tls.is_some() { "https" } else { "http" }
    }
}

type Upstreams = HashMap<String, Arc<Upstream>>;

/// Builds all listeners of a checked configuration, in its order.
pub fn listeners(config: &Config, limits: &Limits) -> Result<Vec<Listener>, String> {
    let client = backend::client(limits)?;
    let upstreams = config
        .upstreams
        .iter()
        .map(|u| Ok((u.name.clone(), Upstream::new(u, client.clone(), limits)?)))
        .collect::<Result<Upstreams, String>>()?;
    let sites = config
        .sites
        .iter()
        .map(|s| site(s, &upstreams).map(Arc::new))
        .collect::<Result<Vec<_>, _>>()?;

    config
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
            })
        })
        .collect()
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

fn site(site: &elisx_config::Site, upstreams: &Upstreams) -> Result<Site, String> {
    let routes = site.routes.iter().map(|route| {
        let action = action(route, upstreams)
            .map_err(|e| format!("site {:?}, route {:?}: {e}", site.hosts, route.path))?;
        Ok(Route::new(&route.path, action))
    });
    Ok(Site::new(routes.collect::<Result<_, String>>()?))
}

fn action(route: &elisx_config::Route, upstreams: &Upstreams) -> Result<Action, String> {
    if route.root.is_some() {
        return Err("\"root\" is not supported yet".into());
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
        let loaded = Arc::new(load_certificate(certificate)?);
        certificates.extend(site.hosts.iter().map(|h| (h.clone(), loaded.clone())));
    }
    let profile = listener.tls_profile.unwrap_or(TlsProfile::Modern);
    let mut tls = server_config(profile, certificates.into_iter().collect())
        .map_err(|e| format!("listener {:?}: {e}", listener.name))?;
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(tls)))
}
