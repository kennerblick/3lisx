//! Which virtual host serves which name on which address.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::{IpAddr, Ipv4Addr, SocketAddr},
};

use elisx_config::{Listener, Protocol, check_host};

use super::server::Server;
use crate::{
    Level::{Differs, LeftOut},
    directive::Directive,
    note::Notes,
};

/// Name of a listener and host.
pub type Key = (String, String);

/// What Apache listens on.
pub struct Sockets(Vec<SocketAddr>);

impl Sockets {
    pub fn collect(notes: &mut Notes, lines: &[Directive]) -> Self {
        let mut sockets = Vec::new();
        for line in lines.iter().filter(|line| line.name == "listen") {
            match socket(line.argument(0)) {
                Some((address, Some(port))) => {
                    if address.is_none() {
                        let message = "only for IPv4, IPv6 needs its own listener";
                        notes.add(Differs, line, message);
                    }
                    let address = address.unwrap_or(Ipv4Addr::UNSPECIFIED.into());
                    sockets.push((address, port).into());
                }
                _ => notes.add(LeftOut, line, "only IP addresses with a port are possible"),
            }
        }
        Self(sockets)
    }

    /// Those that a virtual host uses.
    pub fn of_host(&self, notes: &mut Notes, host: &Directive) -> Vec<SocketAddr> {
        let mut result = Vec::new();
        for text in &host.arguments {
            let Some((address, port)) = socket(text) else {
                let message = format!("{text:?} is not an IP address");
                notes.add(LeftOut, host, message);
                continue;
            };
            let before = result.len();
            for socket in &self.0 {
                if port.is_some_and(|port| port != socket.port()) {
                    continue;
                }
                let (own, is_everywhere) = (socket.ip(), socket.ip().is_unspecified());
                match address {
                    None => result.push(*socket),
                    Some(address) if address == own => result.push(*socket),
                    Some(address) if is_everywhere && address.is_ipv4() == own.is_ipv4() => {
                        result.push((address, socket.port()).into());
                    }
                    Some(_) => {}
                }
            }
            if result.len() == before {
                let message = format!("Apache does not listen on {text:?}");
                notes.add(LeftOut, host, message);
            }
        }
        result.sort();
        result.dedup();
        result
    }

    /// Those that no virtual host uses, so the settings outside of them count.
    pub fn others(&self, used: &BTreeSet<SocketAddr>) -> Vec<SocketAddr> {
        let sockets = self.0.iter().filter(|socket| !used.contains(socket));
        sockets.copied().collect()
    }
}

/// `80`, `*:80`, `192.0.2.1` or `[::1]:443`. No address stands for all of them.
fn socket(text: &str) -> Option<(Option<IpAddr>, Option<u16>)> {
    if let Ok(port) = text.parse() {
        return Some((None, Some(port)));
    }
    let (address, port) = match text.rsplit_once(':') {
        Some((address, port)) if !port.contains(']') => (address, port),
        _ => (text, "*"),
    };
    let port = match port {
        "*" => None,
        port => Some(port.parse().ok()?),
    };
    let address = match address {
        "*" | "_default_" => None,
        address => {
            let address = address.trim_start_matches('[').trim_end_matches(']');
            Some(address.parse().ok()?)
        }
    };
    Some((address, port))
}

/// The names of a server. The first one can come from outside of its virtual host.
fn names(server: &Server) -> Vec<String> {
    let name = server
        .last("servername")
        .map_or("", |line| line.argument(0));
    let name = name.split_once("://").map_or(name, |(_, name)| name);
    let name = name.split(':').next().unwrap_or_default();
    let aliases = server.own.iter();
    let aliases = aliases.filter(|line| line.name == "serveralias");
    let aliases = aliases.flat_map(|line| line.arguments.iter().map(String::as_str));
    let names = [name].into_iter().chain(aliases);
    let names = names.filter(|name| !name.is_empty());
    names.map(str::to_lowercase).collect()
}

/// A server and the addresses that it uses.
pub struct Bound<'a> {
    pub server: Server<'a>,
    pub is_https: bool,
    pub sockets: Vec<SocketAddr>,
}

#[derive(Default)]
pub struct Claims<'b, 'a> {
    /// Who answers.
    pub hosts: BTreeMap<Key, (&'b Bound<'a>, &'b Listener)>,
    /// Names that Apache serves, but 3lisx would not.
    pub missing: BTreeSet<Key>,
    /// Names with stars that 3lisx does not know, such as `a*.example`.
    others: Vec<(&'b str, String)>,
    /// Wildcards that could answer for one of these.
    pub doubts: BTreeMap<Key, String>,
}

impl<'b, 'a> Claims<'b, 'a> {
    /// The first virtual host with a fitting name gets a request, also if a later one fits
    /// better.
    pub fn collect(
        notes: &mut Notes,
        servers: &'b [Bound<'a>],
        listeners: &'b BTreeMap<SocketAddr, Listener>,
    ) -> Self {
        let mut claims = Self {
            hosts: BTreeMap::new(),
            missing: BTreeSet::new(),
            others: Vec::new(),
            doubts: BTreeMap::new(),
        };
        for bound in servers {
            let names = names(&bound.server);
            if names.is_empty() {
                let message = "a site needs host names, requests for all others get status 421";
                notes.add(LeftOut, bound.server.line, message);
            }
            for socket in &bound.sockets {
                let listener = listeners.get(socket);
                let is_same = |l: &&Listener| (l.protocol == Protocol::Https) == bound.is_https;
                let Some(listener) = listener.filter(is_same) else {
                    let message = "another site uses this port on all addresses or with another \
                                   protocol";
                    notes.add(LeftOut, bound.server.line, message);
                    continue;
                };
                for name in &names {
                    claims.add(notes, bound, listener, name);
                }
            }
        }
        claims
    }

    fn add(&mut self, notes: &mut Notes, bound: &'b Bound<'a>, listener: &'b Listener, name: &str) {
        let line = bound.server.line;
        let key = (listener.name.clone(), name.to_owned());
        let is_here = |known: &&Key| known.0 == listener.name;
        let mut known = self.hosts.keys().filter(is_here);
        let mut others = self
            .others
            .iter()
            .filter(|(place, _)| *place == listener.name);
        let by_other = others.any(|(_, pattern)| fits(pattern, name));
        let by_wildcard =
            known.any(|(_, host)| host == name || host.contains('*') && fits(host, name));
        if by_other || by_wildcard {
            let is_own = self
                .hosts
                .get(&key)
                .is_some_and(|(own, _)| std::ptr::eq(*own, bound));
            if !is_own {
                let message = format!("{name:?} already belongs to another site");
                notes.add(LeftOut, line, message);
            }
            if by_other && !by_wildcard {
                self.missing.insert(key);
            }
            return;
        }
        if let Err(message) = check_host(name) {
            notes.add(LeftOut, line, message);
            if name.contains(['*', '?']) {
                self.others.push((&listener.name, name.to_owned()));
            } else {
                self.missing.insert(key);
            }
            return;
        }
        if name.contains('*') {
            let mut others = self.others.iter();
            if let Some((_, other)) = others.find(|(place, _)| *place == listener.name) {
                let message = format!("{other:?} of another site could stand for the same names");
                let doubt = notes.doubt(line, &message);
                self.doubts.insert(key.clone(), doubt);
            }
            notes.add(Differs, line, "a star only stands for one part of a name");
        }
        self.hosts.insert(key, (bound, listener));
    }
}

/// Whether a name fits a pattern, in which stars also stand for dots.
fn fits(pattern: &str, name: &str) -> bool {
    glob::Pattern::new(pattern).is_ok_and(|pattern| pattern.matches(name))
}
