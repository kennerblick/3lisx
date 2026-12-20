use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    iter::once,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    slice::from_ref,
};

use elisx_config::{
    Certificate, Check, Listener, Log, LogFormat, Login, Protocol, SCHEMA_VERSION, Site, Upstream,
};
use serde::Serialize;

use crate::{Import, note::Notes};

pub const NO_LOGIN_PAGE: &str = "only the login server knows its login page. Write its address \
                                 in \"redirect\" of the [[login]], for Authelia \
                                 \"https://auth.example.com/?rd={url}\"";

pub struct ImportedSite {
    pub site: Site,
    /// Why it must not become active before somebody has looked at it.
    pub doubts: Vec<String>,
    /// Where the other server logs its requests.
    pub logs: Vec<Log>,
}

impl ImportedSite {
    fn is_active(&self) -> bool {
        self.doubts.is_empty()
    }
}

#[derive(Default)]
pub struct Parts {
    pub listeners: Vec<Listener>,
    pub certificates: Vec<Certificate>,
    pub upstreams: Vec<Upstream>,
    pub logins: Vec<Login>,
    pub sites: Vec<ImportedSite>,
    /// Names of listeners with the hosts that the other server knows there.
    pub hosts: BTreeSet<(String, String)>,
    /// The directory of the authority for automatic certificates.
    pub authority: Option<String>,
}

/// The names of all parts that some sites use.
struct Used<'a> {
    listeners: BTreeSet<&'a str>,
    certificates: BTreeSet<&'a str>,
    upstreams: BTreeSet<&'a str>,
    logins: BTreeSet<&'a str>,
}

impl Parts {
    pub fn into_import(mut self, source: &str, notes: Notes) -> Result<Import, String> {
        self.doubt_wildcards();
        for site in &mut self.sites {
            let mut seen = HashSet::new();
            site.doubts.retain(|doubt| seen.insert(doubt.clone()));
        }
        let active = self.sites.iter().filter(|site| site.doubts.is_empty());
        let active_sites = active.count();
        Ok(Import {
            text: self.write(source)?,
            notes: notes.sorted(),
            active_sites,
            inactive_sites: self.sites.len() - active_sites,
        })
    }

    /// A site for `*.example.com` would also answer for `a.example.com` if that host is
    /// missing.
    fn doubt_wildcards(&mut self) {
        let mut missing = self.hosts.clone();
        for ImportedSite { site, doubts, .. } in &self.sites {
            for listener in site.listeners.iter().filter(|_| doubts.is_empty()) {
                for host in &site.hosts {
                    missing.remove(&(listener.clone(), host.clone()));
                }
            }
        }
        for ImportedSite { site, doubts, .. } in &mut self.sites {
            let is_affected = |(listener, host): &&(String, String)| {
                let mut hosts = site.hosts.iter();
                site.listeners.contains(listener) && hosts.any(|wildcard| covers(wildcard, host))
            };
            if let Some((_, host)) = missing.iter().find(is_affected) {
                doubts.push(format!("requests for {host:?} would reach it"));
            }
        }
    }

    /// Sites with doubts are commented out, and so is everything that only they use.
    fn write(&self, source: &str) -> Result<String, String> {
        let all = self.used_by(|_| true);
        let active = self.used_by(|site| site.doubts.is_empty());
        let mut text = format!(
            "# Imported from {}. Read the notes of the import before you use this.\n\
             version = {SCHEMA_VERSION}\n",
            source.escape_debug()
        );
        if let Some(authority) = &self.authority {
            let mut certificates = self.certificates.iter();
            let is_active =
                certificates.any(|c| c.acme && active.certificates.contains(c.name.as_str()));
            push_authority(&mut text, authority, is_active);
        }
        for (log, active) in self.logs() {
            push(&mut text, "log", &log, active)?;
        }
        for listener in &self.listeners {
            if all.listeners.contains(&*listener.name) {
                let active = active.listeners.contains(&*listener.name);
                push(&mut text, "listener", listener, active)?;
            }
        }
        for certificate in &self.certificates {
            let active = active.certificates.contains(&*certificate.name);
            push(&mut text, "certificate", certificate, active)?;
        }
        for upstream in &self.upstreams {
            if all.upstreams.contains(&*upstream.name) {
                let active = active.upstreams.contains(&*upstream.name);
                push(&mut text, "upstream", upstream, active)?;
            }
        }
        for login in &self.logins {
            if all.logins.contains(&*login.name) {
                let active = active.logins.contains(&*login.name);
                push(&mut text, "login", login, active)?;
            }
        }
        for ImportedSite { site, doubts, .. } in &self.sites {
            if !doubts.is_empty() {
                text += "\n# This site is not active, because 3lisx would treat its visitors \
                         differently:";
            }
            for doubt in doubts {
                text += &format!("\n# - {}", doubt.replace(char::is_control, " "));
            }
            push(&mut text, "site", site, doubts.is_empty())?;
        }
        Ok(text)
    }

    /// Every log with the hosts that it is for, and whether an active site needs it.
    fn logs(&self) -> Vec<(Log, bool)> {
        let mut known: Vec<&Log> = Vec::new();
        for log in self.sites.iter().flat_map(|site| &site.logs) {
            if !known.contains(&log) {
                known.push(log);
            }
        }
        let mut logs: Vec<_> = known.into_iter().map(|log| self.with_hosts(log)).collect();
        let is_needed = |(log, active): &(Log, bool)| *active && log.format != LogFormat::Errors;
        if logs.iter().any(|(_, active)| *active) && !logs.iter().any(is_needed) {
            // Otherwise, requests would not be logged at all.
            let json = Log {
                format: LogFormat::Json,
                file: None,
                hosts: Vec::new(),
            };
            logs.push((json, true));
        }
        logs
    }

    /// Without hosts if all sites use the log, so that it also has the requests for others.
    /// Failed TLS handshakes belong to no host.
    fn with_hosts(&self, log: &Log) -> (Log, bool) {
        let uses_it = |site: &&ImportedSite| site.logs.contains(log);
        let active = self
            .sites
            .iter()
            .filter(uses_it)
            .any(ImportedSite::is_active);
        let sites = || self.sites.iter().filter(|site| site.is_active() == active);
        let is_for_all = log.format == LogFormat::Errors || sites().all(|site| uses_it(&site));
        let hosts = sites().filter(uses_it).flat_map(|site| &site.site.hosts);
        let hosts: BTreeSet<&String> = hosts.filter(|_| !is_for_all).collect();
        let log = Log {
            hosts: hosts.into_iter().cloned().collect(),
            ..log.clone()
        };
        (log, active)
    }

    fn used_by(&self, choose: impl Fn(&ImportedSite) -> bool) -> Used<'_> {
        let sites = || {
            let chosen = self.sites.iter().filter(|site| choose(site));
            chosen.map(|imported| &imported.site)
        };
        let routes = || sites().flat_map(|site| &site.routes);
        let logins: BTreeSet<&str> = routes().filter_map(|r| r.login.as_deref()).collect();
        let used_logins = self.logins.iter().filter(|l| logins.contains(&*l.name));
        let login_servers = used_logins.map(|login| login.upstream.as_str());
        Used {
            listeners: sites()
                .flat_map(|site| site.listeners.iter().map(String::as_str))
                .collect(),
            certificates: sites()
                .filter_map(|site| site.certificate.as_deref())
                .collect(),
            upstreams: routes()
                .filter_map(|route| route.upstream.as_deref())
                .chain(login_servers)
                .collect(),
            logins,
        }
    }
}

/// Adds an element of the list with this name.
fn push(
    text: &mut String,
    list: &str,
    element: &impl Serialize,
    active: bool,
) -> Result<(), String> {
    let table =
        toml::to_string(&BTreeMap::from([(list, from_ref(element))])).map_err(|e| e.to_string())?;
    push_lines(text, &table, active);
    Ok(())
}

/// Nobody but the operator can agree to the terms.
fn push_authority(text: &mut String, directory: &str, active: bool) {
    let directory = toml::Value::from(directory);
    let table = format!(
        "# Read the terms of service of this certificate authority. If you agree, write true.\n\
         [acme]\n\
         directory = {directory}\n\
         terms_of_service_agreed = false\n"
    );
    push_lines(text, &table, active);
}

fn push_lines(text: &mut String, lines: &str, active: bool) {
    text.push('\n');
    for line in lines.lines() {
        if !active {
            text.push_str(if line.is_empty() { "#" } else { "# " });
        }
        text.push_str(line);
        text.push('\n');
    }
}

/// Whether the wildcard stands for this host.
pub fn covers(wildcard: &str, host: &str) -> bool {
    let parent = host.split_once('.').map(|(_, parent)| parent);
    parent.is_some() && wildcard.strip_prefix("*.") == parent && !host.starts_with('*')
}

/// The name of the upstream with these servers. It is added if it does not exist yet.
pub fn upstream_for(
    known: &mut Vec<Upstream>,
    name: &str,
    servers: Vec<String>,
    check: Option<Check>,
) -> String {
    let is_same = |u: &&Upstream| u.servers == servers && u.check == check;
    if let Some(known) = known.iter().find(is_same) {
        return known.name.clone();
    }
    let name = new_name(name, known.iter().map(|u| u.name.as_str()));
    known.push(Upstream {
        name: name.clone(),
        servers,
        max_requests: None,
        max_waiting: None,
        check,
    });
    name
}

/// The name of a login like this one. It is added if it does not exist yet.
pub fn login_for(known: &mut Vec<Login>, mut login: Login) -> String {
    login.headers.sort_by_key(|name| name.to_ascii_lowercase());
    login
        .headers
        .dedup_by(|one, other| one.eq_ignore_ascii_case(other));
    for known in known.iter() {
        login.name.clone_from(&known.name);
        if login == *known {
            return login.name;
        }
    }
    login.name = new_name(&login.upstream, known.iter().map(|l| l.name.as_str()));
    known.push(login.clone());
    login.name
}

/// One listener for each address, unless another one has the same port on all addresses.
/// An address speaks HTTPS as soon as one of its sites needs it.
pub fn listeners(
    sockets: impl Iterator<Item = (SocketAddr, bool)>,
) -> BTreeMap<SocketAddr, Listener> {
    let mut protocols = BTreeMap::new();
    for (address, https) in sockets {
        *protocols.entry(address).or_insert(false) |= https;
    }
    let mut listeners = BTreeMap::<SocketAddr, Listener>::new();
    for (&address, &https) in &protocols {
        // NGINX and Caddy allow both at the same time, 3lisx does not.
        let everywhere = everywhere(&address);
        if address != everywhere && protocols.contains_key(&everywhere) {
            continue;
        }
        let used = listeners.values().map(|l| l.name.as_str());
        let listener = new_listener(address, https, used);
        listeners.insert(address, listener);
    }
    listeners
}

fn everywhere(address: &SocketAddr) -> SocketAddr {
    match address {
        SocketAddr::V4(_) => (Ipv4Addr::UNSPECIFIED, address.port()).into(),
        SocketAddr::V6(_) => (Ipv6Addr::UNSPECIFIED, address.port()).into(),
    }
}

pub fn new_listener<'a>(
    address: SocketAddr,
    https: bool,
    used: impl Iterator<Item = &'a str> + Clone,
) -> Listener {
    Listener {
        name: new_name(&describe(&address, https), used),
        address,
        protocol: if https {
            Protocol::Https
        } else {
            Protocol::Http
        },
        tls_profile: None,
    }
}

/// `http`, `https6-8443` or `http-127.0.0.1-8080`.
fn describe(address: &SocketAddr, https: bool) -> String {
    let (protocol, usual_port) = if https { ("https", 443) } else { ("http", 80) };
    let mut name = protocol.to_owned();
    if address.is_ipv6() {
        name.push('6');
    }
    if !address.ip().is_unspecified() {
        name += &format!("-{}", address.ip());
    }
    if address.port() != usual_port {
        name += &format!("-{}", address.port());
    }
    name
}

pub fn with_port(host: &str, port: u16) -> String {
    let has_port = host
        .rsplit_once(':')
        .is_some_and(|(_, port)| port.parse::<u16>().is_ok());
    if has_port {
        host.into()
    } else {
        format!("{host}:{port}")
    }
}

/// Turns the text into a name that the configuration accepts and that is not used yet.
pub fn new_name<'a>(text: &str, used: impl Iterator<Item = &'a str> + Clone) -> String {
    let allowed = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let name: String = text
        .replace("*.", "wildcard.")
        .chars()
        .map(|c| if allowed(c) { c } else { '-' })
        .collect();
    let name = match name.trim_matches(['-', '.']) {
        "" => "imported",
        name => name,
    };
    let is_free = |name: &String| !used.clone().any(|used| used == name);
    let numbered = (2..).map(|number| format!("{name}-{number}"));
    once(name.to_owned())
        .chain(numbered)
        .find(is_free)
        .unwrap_or_default()
}
