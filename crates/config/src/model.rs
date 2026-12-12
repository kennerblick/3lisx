use std::net::SocketAddr;

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub version: u32,
    pub health: Option<Health>,
    #[serde(default, rename = "listener")]
    pub listeners: Vec<Listener>,
    #[serde(default, rename = "certificate")]
    pub certificates: Vec<Certificate>,
    #[serde(default, rename = "upstream")]
    pub upstreams: Vec<Upstream>,
    #[serde(default, rename = "site")]
    pub sites: Vec<Site>,
}

/// Answers `GET /health` for monitoring. Off when absent.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Health {
    pub address: SocketAddr,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Listener {
    pub name: String,
    pub address: SocketAddr,
    pub protocol: Protocol,
    /// Only valid for `https`; `modern` when absent.
    pub tls_profile: Option<TlsProfile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Http,
    Https,
}

/// Crypto policy profiles. Their contents are specified in docs/SECURITY.md.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TlsProfile {
    Strict,
    Modern,
    Compatibility,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Certificate {
    pub name: String,
    /// PEM file with the leaf certificate followed by its intermediates.
    pub chain: String,
    /// PEM file with the private key.
    pub key: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Upstream {
    pub name: String,
    /// `http://host:port` or `https://host:port`.
    pub servers: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Site {
    pub hosts: Vec<String>,
    /// Names of the listeners that serve this site.
    pub listeners: Vec<String>,
    /// Required when any listener is `https`.
    pub certificate: Option<String>,
    #[serde(default, rename = "route")]
    pub routes: Vec<Route>,
}

/// Exactly one of `upstream`, `root` and `redirect` must be set.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Route {
    /// Path prefix, matched on segment boundaries.
    pub path: String,
    pub upstream: Option<String>,
    /// Directory with static files.
    pub root: Option<String>,
    /// Absolute `http(s)://` URL. `{host}` and `{uri}` stand for the requested
    /// host and the requested path with query.
    pub redirect: Option<String>,
}
