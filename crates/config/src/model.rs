use std::{collections::BTreeMap, net::SocketAddr};

use serde::{Deserialize, Serialize};

use crate::{Acme, Log};

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub health: Option<Health>,
    pub admin: Option<Admin>,
    pub acme: Option<Acme>,
    #[serde(default)]
    pub limits: Limits,
    #[serde(default, rename = "log")]
    pub logs: Vec<Log>,
    #[serde(default, rename = "listener")]
    pub listeners: Vec<Listener>,
    #[serde(default, rename = "certificate")]
    pub certificates: Vec<Certificate>,
    #[serde(default, rename = "upstream")]
    pub upstreams: Vec<Upstream>,
    #[serde(default, rename = "login")]
    pub logins: Vec<Login>,
    #[serde(default, rename = "site")]
    pub sites: Vec<Site>,
}

/// Answers `GET /health` for monitoring. Off when absent.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    pub address: SocketAddr,
    /// Also answer `GET /metrics`. The figures contain names of sites and backends.
    #[serde(default)]
    pub metrics: bool,
}

/// Where the management process serves its API. Only this process uses it, and
/// only when it starts.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Admin {
    pub address: SocketAddr,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    /// Open connections at a time. Addresses of the same IPv6 network (/64) count
    /// as one client.
    pub connections_per_client: usize,
    /// New connections with TLS in a second, after a burst of five times as many.
    pub handshakes_per_client: u32,
    /// Requests at a time, all clients together. Further ones get status 503.
    pub requests: usize,
    /// Requests at a time. Further ones get status 429.
    pub requests_per_client: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections_per_client: 200,
            handshakes_per_client: 20,
            requests: 5000,
            requests_per_client: 100,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listener {
    pub name: String,
    pub address: SocketAddr,
    pub protocol: Protocol,
    /// Only valid for `https`; `modern` when absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tls_profile: Option<TlsProfile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Http,
    Https,
}

/// Crypto policy profiles. Their contents are specified in docs/SECURITY.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TlsProfile {
    Strict,
    #[serde(rename = "hybrid-p384")]
    HybridP384,
    Modern,
    Compatibility,
}

/// Either `chain` and `key` or `acme` must be set.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Certificate {
    pub name: String,
    /// PEM file with the leaf certificate followed by its intermediates.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chain: Option<String>,
    /// PEM file with the private key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub key: Option<String>,
    /// Obtain and renew the certificate automatically.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub acme: bool,
}

/// Where a certificate is stored, however it was obtained.
#[derive(Debug, Clone)]
pub struct CertificateFiles {
    pub chain: String,
    pub key: String,
}

impl Config {
    /// Those of `site`, and of scripts of other sites that are also its files.
    pub fn program_endings(&self, site: &Site) -> Vec<String> {
        let others = self.sites.iter().flat_map(|site| &site.routes);
        let shared = others.filter(|route| site.shares_files_with(route));
        let shared = shared.filter_map(|route| route.ending.clone().or(route.script_ending()));
        site.program_endings().into_iter().chain(shared).collect()
    }

    /// Roughly how many entries it has. Long paths count more than once.
    pub fn size(&self) -> usize {
        let of_route = |route: &Route| 1 + route.path.len() / 100;
        let of_site = |site: &Site| {
            let routes: usize = site.routes.iter().map(of_route).sum();
            1 + site.hosts.len() + site.listeners.len() + site.headers.len() + routes
        };
        let of_upstream = |upstream: &Upstream| 1 + upstream.servers.len();
        self.listeners.len()
            + self.certificates.len()
            + self.logs.len()
            + self
                .logins
                .iter()
                .map(|l| 1 + l.headers.len())
                .sum::<usize>()
            + self.upstreams.iter().map(of_upstream).sum::<usize>()
            + self.sites.iter().map(of_site).sum::<usize>()
    }

    /// `None` only for a configuration that did not pass [`validate`](crate::validate).
    pub fn files_of(&self, certificate: &Certificate) -> Option<CertificateFiles> {
        if certificate.acme {
            let file = self.acme.as_ref()?.certificate_file(&certificate.name);
            return Some(CertificateFiles {
                chain: file.clone(),
                key: file,
            });
        }
        Some(CertificateFiles {
            chain: certificate.chain.clone()?,
            key: certificate.key.clone()?,
        })
    }

    pub fn sites_of<'a>(&'a self, certificate: &'a Certificate) -> impl Iterator<Item = &'a Site> {
        let name = Some(certificate.name.as_str());
        self.sites
            .iter()
            .filter(move |site| site.certificate.as_deref() == name)
    }

    pub fn hosts_of<'a>(&'a self, certificate: &'a Certificate) -> impl Iterator<Item = &'a str> {
        self.sites_of(certificate)
            .flat_map(|site| site.hosts.iter().map(String::as_str))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upstream {
    pub name: String,
    /// `http://host:port`, `https://host:port`, `fastcgi://host:port` or
    /// `fastcgi:///path/of/socket`.
    pub servers: Vec<String>,
    /// Requests that all servers together get at a time, 64 without an entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_requests: Option<usize>,
    /// Further requests that wait for a moment, 128 without an entry. Others get status 503.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_waiting: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<Check>,
}

impl Upstream {
    pub fn most_requests(&self) -> usize {
        self.max_requests.unwrap_or(64)
    }

    pub fn most_waiting(&self) -> usize {
        self.max_waiting.unwrap_or(128)
    }

    pub fn speaks_fastcgi(&self) -> bool {
        self.servers.iter().any(|s| s.starts_with("fastcgi://"))
    }
}

/// Servers that fail this check get no requests while others work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    /// Requested with `GET`, may contain a query.
    pub path: String,
    #[serde(default = "Check::default_status")]
    pub status: u16,
    #[serde(default = "Check::default_interval")]
    pub interval_seconds: u64,
}

impl Check {
    fn default_status() -> u16 {
        200
    }

    fn default_interval() -> u64 {
        10
    }
}

/// A server that decides for every request whether it may pass, such as Authelia (ADR-0036).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Login {
    pub name: String,
    pub upstream: String,
    /// Where the server answers such questions, may contain a query.
    pub path: String,
    /// The longest wait for its answer.
    #[serde(default = "Login::default_timeout")]
    pub timeout_seconds: u64,
    /// Taken from its answer and given to the backend. Never accepted from clients.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
    /// The page where people log in. `{url}` is replaced by the address they asked for.
    /// Without it, they get status 401.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redirect: Option<String>,
}

impl Login {
    pub fn default_timeout() -> u64 {
        5
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    /// Only needed to change the site with the API.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub hosts: Vec<String>,
    /// Names of the listeners that serve this site.
    pub listeners: Vec<String>,
    /// Required when any listener is `https`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub certificate: Option<String>,
    /// Name of the login for all routes that have none of their own and are not public.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<RequestLimit>,
    /// Bytes per second that a client has to send or accept on average, 500 without an
    /// entry. 0 switches it off.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_client_rate: Option<u32>,
    /// The largest body of a request that is forwarded, 100 without an entry.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_body_mib: Option<u32>,
    /// Compress text answers of backends. Off by default because of BREACH (ADR-0031).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub compress_backend: bool,
    /// Keep answers of backends that allow it in memory (ADR-0032).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cache: bool,
    /// Log what follows the `?` of an address, without known secrets (ADR-0037).
    #[serde(default = "Site::logs_query", skip_serializing_if = "Clone::clone")]
    pub log_query: bool,
    /// Set in every response of the site. An empty value removes the header.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub headers: BTreeMap<String, String>,
    #[serde(default, rename = "route")]
    pub routes: Vec<Route>,
}

impl Site {
    /// Files with these endings are meant for a backend, so nobody may see their content.
    pub fn program_endings(&self) -> Vec<String> {
        let routes = self.routes.iter().filter(|route| route.root.is_none());
        let endings = routes.filter_map(|route| route.ending.clone().or(route.script_ending()));
        endings.collect()
    }

    /// Whether files of the site could be scripts of `route`, which can belong to another site.
    pub fn shares_files_with(&self, route: &Route) -> bool {
        let slash = |path: &str| format!("{}/", path.trim_end_matches('/'));
        let Some(scripts) = route.script_root.as_deref().map(slash) else {
            return false;
        };
        let mut roots = self.routes.iter().filter_map(|r| r.root.as_deref());
        roots.any(|root| {
            let root = slash(root);
            root.starts_with(&scripts) || scripts.starts_with(&root)
        })
    }

    const DEFAULT_MAX_BODY_MIB: u32 = 100;

    fn logs_query() -> bool {
        true
    }

    pub fn max_body_bytes(&self) -> u64 {
        u64::from(self.max_body_mib.unwrap_or(Self::DEFAULT_MAX_BODY_MIB)) << 20
    }

    /// The slowest client for a route, in bytes per second. 0 if any is allowed.
    pub fn min_client_rate_of(&self, route: &Route) -> u32 {
        let rate = route.min_client_rate.or(self.min_client_rate);
        rate.unwrap_or(500)
    }

    /// The login that a request to this route needs. `None` if it is open to everybody.
    pub fn login_of<'a>(&'a self, route: &'a Route) -> Option<&'a str> {
        let of_site = self.login.as_deref().filter(|_| !route.public);
        route.login.as_deref().or(of_site)
    }
}

/// For every client on its own. Addresses of the same IPv6 network (/64) count as
/// one client.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestLimit {
    pub requests_per_second: u32,
    /// Requests that are possible at once after a pause.
    pub burst: u32,
}

/// Exactly one of `upstream`, `root` and `redirect` must be set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    /// Path prefix, matched on segment boundaries.
    pub path: String,
    /// Only `path` itself, nothing below it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exact: bool,
    /// Only paths with a segment that ends like this, for example `.php`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ending: Option<String>,
    /// Name of the login that protects this route.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub login: Option<String>,
    /// Open to everybody, although the site has a login.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub public: bool,
    /// Counts in addition to the limit of the site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<RequestLimit>,
    /// Instead of the one of the site.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min_client_rate: Option<u32>,
    /// How long the backend may be silent within an answer, 75 without an entry (ADR-0052).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub idle_seconds: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upstream: Option<String>,
    /// Directory with static files. The whole requested path is appended to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// Files in `root` that stand for a directory, the preferred first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<Vec<String>>,
    /// Directory of the scripts that a FastCGI `upstream` runs. The whole requested path is
    /// appended to it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script_root: Option<String>,
    /// Absolute `http(s)://` URL. `{host}` and `{uri}` stand for the requested
    /// host and the requested path with query.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub redirect: Option<String>,
}

impl Route {
    /// Such as `.py`, if the route is for a single script.
    pub fn script_ending(&self) -> Option<String> {
        let name = self.path.rsplit('/').next().unwrap_or_default();
        let (_, ending) = name.rsplit_once('.')?;
        let is_usual = !ending.is_empty() && ending.bytes().all(|b| b.is_ascii_alphanumeric());
        let is_script = self.exact && self.script_root.is_some();
        (is_script && is_usual).then(|| format!(".{}", ending.to_ascii_lowercase()))
    }

    pub fn index_files(&self) -> Vec<String> {
        let default = || vec!["index.html".into()];
        self.index.clone().unwrap_or_else(default)
    }

    /// For people, such as `/app`, `/app/*.php` or `/app/a.php (exact)`.
    pub fn title(&self) -> String {
        match &self.ending {
            Some(ending) => format!("{}/*{ending}", self.path.trim_end_matches('/')),
            None if self.exact => format!("{} (exact)", self.path),
            None => self.path.clone(),
        }
    }
}
