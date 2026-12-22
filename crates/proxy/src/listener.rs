use std::{collections::HashMap, sync::Arc, time::Duration};

use elisx_config::{Config, HostMap, Protocol, RequestLimit, Scope, TlsProfile};
use elisx_tls::{LoadedCertificates, covers, server_config, validity};
use hyper::header::HeaderName;
use tokio_rustls::TlsAcceptor;

use crate::{
    backend::{Clients, Upstream},
    cache::Cache,
    challenges::Challenges,
    files::{Compressor, Files},
    headers::HeaderRules,
    limits::Limits,
    log::Logs,
    login::Login,
    metrics::{CertificateInUse, Configured, Metrics},
    pace::MinRate,
    routing::{Action, Route, Routes, Site, Terms},
    scripts::Scripts,
    throttle::Throttle,
};

/// Everything needed to answer requests on one address.
pub struct Listener {
    pub name: String,
    pub tls: Option<TlsAcceptor>,
    pub sites: HostMap<Arc<Site>>,
    pub challenges: Challenges,
    pub metrics: Metrics,
    pub logs: Arc<Logs>,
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
type Logins = HashMap<String, Arc<Login>>;

/// What all sites have in common.
struct Shared<'a> {
    upstreams: &'a Upstreams,
    logins: &'a Logins,
    identity: Arc<[HeaderName]>,
    cache: &'a Arc<Cache>,
    compressor: Arc<Compressor>,
    limits: &'a Limits,
    /// How many of them there are.
    throttles: usize,
}

/// The listeners of a checked configuration, in its order, and what to look at for
/// the metrics.
pub fn build(
    config: &Config,
    certificates: &LoadedCertificates,
    limits: &Limits,
    challenges: &Challenges,
    metrics: &Metrics,
    cache: &Arc<Cache>,
    logs: &Arc<Logs>,
) -> Result<(Vec<Listener>, Configured), String> {
    let clients = Clients::new(limits)?;
    let upstreams = config
        .upstreams
        .iter()
        .map(|u| Ok((u.name.clone(), Upstream::new(u, clients.clone(), limits)?)))
        .collect::<Result<Upstreams, String>>()?;
    let logins = config
        .logins
        .iter()
        .map(|login| Ok((login.name.clone(), Arc::new(new_login(login, &upstreams)?))))
        .collect::<Result<Logins, String>>()?;
    let identity: Arc<[HeaderName]> = logins.values().flat_map(|l| l.headers()).cloned().collect();
    let shared = Shared {
        upstreams: &upstreams,
        logins: &logins,
        identity,
        cache,
        compressor: Arc::default(),
        limits,
        throttles: count_throttles(config),
    };
    let sites = config
        .sites
        .iter()
        .enumerate()
        .map(|(i, s)| site(config, i, s, &shared).map(Arc::new))
        .collect::<Result<Vec<_>, _>>()?;

    let listeners = config
        .listeners
        .iter()
        .map(|listener| {
            Ok(Listener {
                name: listener.name.clone(),
                tls: match listener.protocol {
                    Protocol::Http => None,
                    Protocol::Https => Some(tls_acceptor(config, certificates, listener)?),
                },
                sites: sites_of(config, &listener.name)
                    .flat_map(|(i, s)| s.hosts.iter().map(move |h| (i, h)))
                    .map(|(i, host)| (host.clone(), sites[i].clone()))
                    .collect(),
                challenges: challenges.clone(),
                metrics: metrics.clone(),
                logs: logs.clone(),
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
                let (valid_from, expires) = validity(certificates.get(&certificate.name)?)?;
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

fn count_throttles(config: &Config) -> usize {
    let of_sites = config.sites.iter().map(|site| &site.limit);
    let routes = config.sites.iter().flat_map(|site| &site.routes);
    let limits = of_sites.chain(routes.map(|route| &route.limit));
    limits.flatten().count()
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
    config: &Config,
    index: usize,
    site: &elisx_config::Site,
    shared: &Shared<'_>,
) -> Result<Site, String> {
    let in_site = |e: String| format!("site {:?}, {e}", site.hosts);
    let throttle = |limit: &Option<RequestLimit>| {
        let limit = limit.as_ref()?;
        Some(Throttle::new(limit, shared.throttles))
    };
    let programs: Arc<[String]> = config.program_endings(site).into();
    let routes = site.routes.iter().map(|route| {
        let action = action(route, shared, &programs)
            .map_err(|e| in_site(format!("route {:?}: {e}", route.title())))?;
        let login = site.login_of(route).map(|name| {
            let login = shared.logins.get(name).cloned();
            login.ok_or_else(|| in_site(format!("unknown login {name:?}")))
        });
        Ok(Route {
            terms: Terms::of(config, site, route),
            scope: Scope::of(route),
            throttle: throttle(&route.limit),
            min_rate: MinRate {
                bytes_per_second: site.min_client_rate_of(route),
                patience: shared.limits.client_patience,
            },
            idle: Duration::from_secs(route.idle_seconds.unwrap_or_default()),
            login: login.transpose()?,
            action,
        })
    });
    Ok(Site {
        index,
        name: site.hosts.first().cloned().unwrap_or_default(),
        log_query: site.log_query,
        throttle: throttle(&site.limit),
        identity: shared.identity.clone(),
        max_body: site.max_body_bytes(),
        compress_backend: site.compress_backend,
        cache: site.cache.then(|| shared.cache.clone()),
        headers: HeaderRules::new(&site.headers).map_err(in_site)?,
        routes: Routes::new(routes.collect::<Result<_, String>>()?),
    })
}

fn new_login(login: &elisx_config::Login, upstreams: &Upstreams) -> Result<Login, String> {
    let upstream = find_upstream(&login.upstream, upstreams);
    upstream
        .and_then(|upstream| Login::new(login, upstream))
        .map_err(|e| format!("login {:?}: {e}", login.name))
}

fn action(
    route: &elisx_config::Route,
    shared: &Shared<'_>,
    programs: &Arc<[String]>,
) -> Result<Action, String> {
    if let Some(root) = &route.root {
        return Ok(Action::Serve(Files::new(
            root,
            &route.index_files(),
            programs.clone(),
            shared.compressor.clone(),
        )));
    }
    if let Some(target) = &route.redirect {
        return Ok(Action::Redirect(target.clone()));
    }
    let name = route.upstream.as_deref().unwrap_or_default();
    let upstream = find_upstream(name, shared.upstreams)?;
    Ok(match &route.script_root {
        Some(root) => Action::Run(Scripts::new(upstream, root, route.ending.clone())),
        None => Action::Forward(upstream),
    })
}

fn find_upstream(name: &str, upstreams: &Upstreams) -> Result<Arc<Upstream>, String> {
    let upstream = upstreams.get(name).cloned();
    upstream.ok_or_else(|| format!("unknown upstream {name:?}"))
}

fn tls_acceptor(
    config: &Config,
    certificates: &LoadedCertificates,
    listener: &elisx_config::Listener,
) -> Result<TlsAcceptor, String> {
    let mut by_host = Vec::new();
    for (_, site) in sites_of(config, &listener.name) {
        let name = site.certificate.as_deref().unwrap_or_default();
        let certificate = config
            .certificates
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("unknown certificate {name:?}"))?;
        let loaded = match certificates.usable(name) {
            Some(loaded) => loaded,
            // Not obtained yet, or expired. Handshakes for these hosts are refused until then.
            None if certificate.acme => continue,
            None => return Err(format!("certificate {name:?} has not passed the checks")),
        };
        let hosts = site.hosts.iter();
        by_host.extend(
            hosts
                .filter(|host| !certificate.acme || covers(loaded, host))
                .map(|host| (host.clone(), loaded.clone())),
        );
    }
    let profile = listener.tls_profile.unwrap_or(TlsProfile::Modern);
    let mut tls = server_config(profile, by_host.into_iter().collect())
        .map_err(|e| format!("listener {:?}: {e}", listener.name))?;
    tls.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Ok(TlsAcceptor::from(Arc::new(tls)))
}
