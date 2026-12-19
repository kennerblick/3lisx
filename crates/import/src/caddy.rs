//! `lexer` and `parser` read a Caddyfile with everything that it imports, `options` its
//! global options and the addresses of sites. `handlers` follows the directives of a site in
//! the `order` of Caddy, with the help of `matcher`, `files`, `headers`, `login`,
//! `proxy` and `redirect`. `tls` finds the certificate. `known` contains what 3lisx can do without.

mod files;
mod handlers;
mod headers;
mod known;
mod lexer;
mod login;
mod matcher;
mod options;
mod order;
mod parser;
mod proxy;
mod redirect;
#[cfg(test)]
mod tests;
mod tls;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    env,
    net::SocketAddr,
    path::Path,
};

use elisx_config::{Certificate, Listener, Login, Protocol, Upstream, check_host};
use options::{Address, Options, addresses};
use parser::{Reader, Variables};

use crate::{
    Import,
    Level::{Differs, LeftOut},
    arrange::Answer,
    budget::Budget,
    directive::Directive,
    disk::Disk,
    group::{self, Group},
    note::Notes,
    output::{Parts, covers, listeners},
    route::Action,
};

/// Why something is left out, and the setting that is the reason.
type Refusal<'a> = (&'a Directive, String);

/// What all sites share.
struct Context<'a> {
    notes: Notes,
    options: Options,
    named_routes: &'a HashMap<String, Directive>,
    upstreams: Vec<Upstream>,
    logins: Vec<Login>,
    certificates: Vec<Certificate>,
    /// The one for automatic certificates.
    authority: Option<String>,
}

/// A host of a site on one listener.
struct Place<'a> {
    site: &'a Directive,
    host: String,
    listener: Listener,
}

impl Place<'_> {
    fn is_https(&self) -> bool {
        self.listener.protocol == Protocol::Https
    }

    fn scheme(&self) -> &'static str {
        if self.is_https() { "https" } else { "http" }
    }

    fn has_usual_port(&self) -> bool {
        self.listener.address.port() == if self.is_https() { 443 } else { 80 }
    }
}

/// Reads a Caddyfile and everything that it imports. Caddy does not have to be installed.
pub fn import(path: &Path) -> Result<Import, String> {
    let name = path.display().to_string();
    let variables = |name: &str| env::var(name).ok();
    let budget = Budget::default();
    let disk = Disk::Real(&budget);
    convert(&name, &disk.read(path)?, &variables, disk)
}

/// Translates the first of these files, which are given as name and content. It can import
/// the others.
pub fn import_files(files: &[(&str, &str)]) -> Result<Import, String> {
    let (name, text) = files.first().ok_or("a file is missing")?;
    convert(name, text, &|_| None, Disk::Held(files, &Budget::default()))
}

/// Translates a single text. It cannot import other files.
pub fn import_text(text: &str) -> Result<Import, String> {
    convert("Caddyfile", text, &|_| None, Disk::Listed(&[]))
}

fn convert(name: &str, text: &str, variables: Variables, disk: Disk) -> Result<Import, String> {
    let mut notes = Notes::default();
    let file = Reader::new(&mut notes, variables, disk).read(name, text)?;
    let mut context = Context {
        options: Options::collect(&mut notes, &file.global),
        notes,
        named_routes: &file.named_routes,
        upstreams: Vec::new(),
        logins: Vec::new(),
        certificates: Vec::new(),
        authority: None,
    };
    let sites: Vec<Site> = file
        .sites
        .iter()
        .filter_map(|site| Site::read(&mut context, site))
        .collect();
    let sockets = sites.iter().flat_map(|site| site.sockets(&context.options));
    let listeners = listeners(sockets);
    let hosts = claim(&mut context, &sites, &listeners);
    let mut groups = Vec::new();
    for ((_, host), (site, listener)) in &hosts {
        let place = Place {
            site: site.directive,
            host: host.clone(),
            listener: (*listener).clone(),
        };
        groups.extend(answer(&mut context, &place));
    }
    let redirects = redirects(&context.options, &hosts, &listeners);
    let mut known: BTreeSet<(String, String)> = hosts.into_keys().collect();
    let names = |group: &Group| (group.listeners[0].clone(), group.hosts[0].clone());
    known.extend(redirects.iter().map(names));
    groups.extend(redirects);

    let parts = Parts {
        sites: group::sites(groups, &mut context.certificates),
        listeners: listeners.values().cloned().collect(),
        certificates: context.certificates,
        upstreams: context.upstreams,
        logins: context.logins,
        hosts: known,
        authority: context.authority,
    };
    parts.into_import(name, context.notes)
}

struct Site<'a> {
    directive: &'a Directive,
    /// With the sockets that they need.
    addresses: Vec<(Address, Vec<SocketAddr>)>,
}

impl<'a> Site<'a> {
    fn read(context: &mut Context, directive: &'a Directive) -> Option<Self> {
        let mut binds = context.options.addresses.clone();
        for bind in directive.named("bind") {
            match addresses(bind) {
                Ok(addresses) => binds = addresses,
                Err(message) => {
                    context.notes.add(LeftOut, bind, message);
                    return None;
                }
            }
        }
        if binds
            .iter()
            .any(|address| address.is_ipv4() && address.is_unspecified())
        {
            let message = "only for IPv4, IPv6 needs its own listener";
            context.notes.add(Differs, directive, message);
        }
        let texts = directive.arguments.iter();
        let addresses = texts.filter_map(|text| {
            let address = Address::parse(text, &context.options);
            if address.is_none() {
                let message = format!("{text:?} is not an address that 3lisx can use");
                context.notes.add(LeftOut, directive, message);
            }
            let address = address?;
            let sockets = binds.iter().map(|ip| (*ip, address.port).into());
            let sockets = sockets.collect();
            Some((address, sockets))
        });
        Some(Self {
            addresses: addresses.collect(),
            directive,
        })
    }

    /// All that it needs, also for the redirects to HTTPS.
    fn sockets(&self, options: &Options) -> Vec<(SocketAddr, bool)> {
        let mut result = Vec::new();
        for (address, sockets) in &self.addresses {
            for socket in sockets {
                result.push((*socket, address.is_https));
                if address.is_https && options.redirects_to_https {
                    result.push(((socket.ip(), options.http_port).into(), false));
                }
            }
        }
        result
    }
}

/// Name of a listener and host, with the site that serves it.
type Hosts<'a> = BTreeMap<(String, String), (&'a Site<'a>, &'a Listener)>;

/// Finds out which site serves which host. The one with the most exact address does.
fn claim<'a>(
    context: &mut Context,
    sites: &'a [Site<'a>],
    listeners: &'a BTreeMap<SocketAddr, Listener>,
) -> Hosts<'a> {
    let mut hosts = Hosts::new();
    let mut open = Vec::new();
    for site in sites {
        for (address, sockets) in &site.addresses {
            for socket in sockets {
                let listener = listeners.get(socket);
                let is_https = |l: &&Listener| (l.protocol == Protocol::Https) == address.is_https;
                let Some(listener) = listener.filter(is_https) else {
                    let message = "another site uses this port on all addresses or with another \
                                   protocol";
                    context.notes.add(LeftOut, site.directive, message);
                    continue;
                };
                if address
                    .host
                    .as_ref()
                    .is_none_or(|host| host.starts_with("*."))
                {
                    open.push((site, address, listener));
                }
                let Some(host) = &address.host else { continue };
                if let Err(message) = check_host(host) {
                    context.notes.add(LeftOut, site.directive, message);
                    continue;
                }
                let key = (listener.name.clone(), host.clone());
                let (first, _) = hosts.entry(key).or_insert((site, listener));
                if !std::ptr::eq(*first, site) {
                    let message = format!("{host:?} already belongs to another site");
                    context.notes.add(LeftOut, site.directive, message);
                }
            }
        }
    }
    // Wildcards and sites for all hosts can have conditions for certain hosts.
    for (site, address, listener) in open {
        let names = matcher::hosts(site.directive.children()).into_iter();
        let is_inside = |host: &String| match &address.host {
            Some(wildcard) => covers(wildcard, host),
            None => true,
        };
        let names: Vec<String> = names.filter(is_inside).collect();
        if address.host.is_none() {
            let message = "a site needs host names, requests for all others get status 421";
            context.notes.add(LeftOut, site.directive, message);
        }
        for host in names {
            let key = (listener.name.clone(), host);
            hosts.entry(key).or_insert((site, listener));
        }
    }
    hosts
}

/// `None` if nothing of the site can be used for the host.
fn answer<'a>(context: &mut Context<'a>, place: &Place<'a>) -> Option<Group> {
    let mut answer = handlers::convert(context, place);
    if answer.routes.is_empty() {
        let message = format!("nothing answers requests for {:?}", place.host);
        context.notes.add(LeftOut, place.site, message);
        return None;
    }
    let mut certificate = None;
    if place.is_https() {
        match tls::certificate(context, place) {
            Ok(source) => certificate = Some(source),
            Err((line, message)) => answer.doubts.push(context.notes.doubt(line, &message)),
        }
        let message = "only TLS 1.3 is possible, unless the listener gets tls_profile = \
                       \"compatibility\"";
        context.notes.add(Differs, place.site, message);
    }
    answer.doubts.extend(context.options.doubts.iter().cloned());
    Some(Group {
        hosts: vec![place.host.clone()],
        listeners: vec![place.listener.name.clone()],
        answer,
        certificate,
    })
}

/// What Caddy adds for hosts with HTTPS that have no site of their own for HTTP.
fn redirects(
    options: &Options,
    hosts: &Hosts,
    listeners: &BTreeMap<SocketAddr, Listener>,
) -> Vec<Group> {
    let mut groups = BTreeMap::new();
    for ((_, host), (_, listener)) in hosts {
        if listener.protocol != Protocol::Https || !options.redirects_to_https {
            continue;
        }
        let socket = (listener.address.ip(), options.http_port).into();
        let http = listeners.get(&socket);
        let Some(http) = http.filter(|http| http.protocol == Protocol::Http) else {
            continue;
        };
        let key = (http.name.clone(), host.clone());
        if hosts.contains_key(&key) {
            continue;
        }
        let target = match listener.address.port() {
            443 => "https://{host}{uri}".to_owned(),
            port => format!("https://{{host}}:{port}{{uri}}"),
        };
        groups.entry(key).or_insert_with(|| Group {
            hosts: vec![host.clone()],
            listeners: vec![http.name.clone()],
            answer: Answer {
                routes: vec![("/".into(), Action::Redirect(target))],
                ..Answer::default()
            },
            certificate: None,
        });
    }
    groups.into_values().collect()
}
