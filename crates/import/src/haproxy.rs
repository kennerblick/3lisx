//! `words` and `parser` read the files, and `proxy` puts together what counts for a frontend
//! or backend. `condition` finds out for which requests a rule counts, with the help of
//! `criterion`, `host` and `sample`. `steps` contains the order of HAProxy, and `routes`
//! follows a request through it. `bind`, `headers`, `servers` and `text` translate single
//! settings, and `known` contains what 3lisx can do without.

mod bind;
mod condition;
mod criterion;
mod headers;
mod host;
mod known;
mod parser;
mod proxy;
mod routes;
mod sample;
mod servers;
mod steps;
#[cfg(test)]
mod tests;
mod text;
mod words;

use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    env,
    net::SocketAddr,
    path::{self, Path, PathBuf},
    rc::Rc,
};

use bind::Bind;
use elisx_config::{Certificate, Listener, Protocol, Upstream, check_host};
use parser::Parser;
use proxy::Proxy;
use words::Variables;

use crate::{
    Import,
    Level::{Differs, LeftOut, NotNeeded},
    budget::Budget,
    certificate::Source,
    directive::Directive,
    disk::Disk,
    group::{self, Group},
    note::Notes,
    output::{Parts, listeners},
};

/// Why something is left out, and the setting that is the reason.
type Refusal<'a> = (&'a Directive, String);

/// What all sites share.
struct Context<'a> {
    notes: Notes,
    disk: Disk<'a>,
    /// Where relative names of files start.
    directory: PathBuf,
    /// `crt-base`
    certificate_directory: PathBuf,
    /// The lines of lists and maps that have been read.
    files: HashMap<String, Option<Rc<Vec<String>>>>,
    /// The numbers of backends that get requests.
    used: HashSet<usize>,
    upstreams: Vec<Upstream>,
    certificates: Vec<Certificate>,
}

impl Context<'_> {
    /// The lines of a list or map without comments. `None` if it cannot be read.
    fn lines(&mut self, place: &Directive, name: &str) -> Option<Rc<Vec<String>>> {
        if let Some(known) = self.files.get(name) {
            return known.clone();
        }
        let lines = match self.disk.read(&self.directory.join(name)) {
            Ok(text) => {
                let lines = text.lines().map(str::trim);
                let lines = lines.filter(|line| !line.is_empty() && !line.starts_with('#'));
                Some(Rc::new(lines.map(str::to_owned).collect()))
            }
            Err(message) => {
                self.notes.add(LeftOut, place, message);
                None
            }
        };
        self.files.insert(name.into(), lines.clone());
        lines
    }

    /// Unlike `Disk::has`, not for files in a directory that nobody may look at.
    fn exists(&self, path: &str) -> bool {
        match self.disk {
            Disk::Real(_) => Path::new(path).exists(),
            Disk::Listed(_) | Disk::Held(..) => self.disk.has(path),
        }
    }
}

/// A host of a proxy on one listener.
struct Place<'a> {
    /// The number of the proxy.
    proxy: usize,
    bind: &'a Bind<'a>,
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

    /// What browsers add to the host, for example `:8080`.
    fn unusual_port(&self) -> String {
        let usual = if self.is_https() { 443 } else { 80 };
        match self.listener.address.port() {
            port if port == usual => String::new(),
            port => format!(":{port}"),
        }
    }

    fn host_with_port(&self) -> String {
        self.host.clone() + &self.unusual_port()
    }

    /// The address of the site as the beginning of a target.
    fn origin(&self) -> String {
        format!("{}://{{host}}{}", self.scheme(), self.unusual_port())
    }
}

/// Reads the files that HAProxy gets with `-f`. HAProxy does not have to be installed.
pub fn import(paths: &[&Path]) -> Result<Import, String> {
    let mut files = Vec::new();
    let budget = Budget::default();
    let disk = Disk::Real(&budget);
    for path in paths {
        files.push((path.display().to_string(), disk.read(path)?));
    }
    let first = paths.first().ok_or("a file is missing")?;
    let first = path::absolute(first).map_err(|e| format!("{}: {e}", first.display()))?;
    let directory = first.parent().unwrap_or(&first);
    let variables = |name: &str| env::var(name).ok();
    convert(&files, directory, &variables, disk)
}

/// Translates the first of these files, which are given as name and content. It can name the
/// others, such as lists.
pub fn import_files(files: &[(&str, &str)]) -> Result<Import, String> {
    let (name, text) = files.first().ok_or("a file is missing")?;
    let texts = [((*name).to_owned(), (*text).to_owned())];
    let directory = Path::new(name).parent().unwrap_or(Path::new("/"));
    let budget = Budget::default();
    convert(&texts, directory, &|_| None, Disk::Held(files, &budget))
}

/// Translates a single text. `files` are all files that exist, directories end with a slash.
pub fn import_text(text: &str, files: &[&str]) -> Result<Import, String> {
    let texts = [("haproxy.cfg".to_owned(), text.to_owned())];
    let directory = Path::new("/etc/haproxy");
    convert(&texts, directory, &|_| None, Disk::Listed(files))
}

fn convert(
    files: &[(String, String)],
    directory: &Path,
    variables: Variables,
    disk: Disk,
) -> Result<Import, String> {
    let mut parser = Parser::new(variables);
    for (name, text) in files {
        parser.read(name, text)?;
    }
    let sections = parser.sections;
    let mut context = Context {
        notes: Notes::default(),
        disk,
        directory: directory.into(),
        certificate_directory: directory.into(),
        files: HashMap::new(),
        used: HashSet::new(),
        upstreams: Vec::new(),
        certificates: Vec::new(),
    };
    for section in &sections {
        explain(&mut context, section);
    }
    let proxies = proxy::collect(&mut context, &sections);
    let open = proxies.iter().enumerate().filter(|(_, p)| p.is_open());
    let open: Vec<(usize, Vec<Bind>)> = open
        .map(|(number, proxy)| (number, bind::collect(&mut context, proxy)))
        .collect();
    let sockets = open.iter().flat_map(|(_, binds)| binds).flat_map(|bind| {
        let sockets = bind.sockets.iter();
        sockets.map(|socket| (*socket, bind.is_https))
    });
    let listeners = listeners(sockets);

    let mut claims = Claims::default();
    for (number, binds) in &open {
        let hosts = hosts(&mut context, &proxies, &proxies[*number]);
        for bind in binds {
            for socket in &bind.sockets {
                claims.add(
                    &mut context.notes,
                    &listeners,
                    *number,
                    bind,
                    *socket,
                    &hosts,
                );
            }
        }
    }
    let mut groups = Vec::new();
    for (key, place) in &claims.places {
        if let Some(mut group) = answer(&mut context, &proxies, place) {
            let is_other = |(known, proxy): &&(Key, usize)| known == key && *proxy != place.proxy;
            if claims.missing.iter().any(|missing| is_other(&missing)) {
                let message = format!("{:?} also belongs to another frontend", place.host);
                let doubt = context.notes.doubt(place.bind.line, &message);
                group.answer.doubts.push(doubt);
            }
            groups.push(group);
        }
    }
    for (number, proxy) in proxies.iter().enumerate() {
        if !proxy.is_open() && !context.used.contains(&number) {
            let message = "no host leads to this backend";
            context.notes.add(LeftOut, proxy.section, message);
        }
    }
    let missing = claims.missing.into_iter().map(|(key, _)| key);
    let hosts = claims.places.into_keys().chain(missing);
    let parts = Parts {
        logins: Vec::new(),
        sites: group::sites(groups, &mut context.certificates),
        listeners: listeners.into_values().collect(),
        certificates: context.certificates,
        upstreams: context.upstreams,
        hosts: hosts.collect(),
        authority: None,
    };
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    parts.into_import(&names.join(", "), context.notes)
}

/// Notes about a section that is not for requests.
fn explain(context: &mut Context, section: &Directive) {
    if section.name != "global" {
        // All others are proxies.
        let _ = known::explain(&mut context.notes, section, "section", &section.name);
        return;
    }
    for line in section.children() {
        if line.name == "crt-base" {
            let directory = context.directory.join(line.argument(0));
            context.certificate_directory = directory;
        } else {
            let message = "only concerns the process of HAProxy";
            context.notes.add(NotNeeded, line, message);
        }
    }
}

/// All hosts that a frontend and its backends name.
fn hosts(context: &mut Context, proxies: &[Proxy], proxy: &Proxy) -> Vec<String> {
    let choices = proxy
        .named("use_backend")
        .chain(proxy.named("default_backend"));
    let names: BTreeSet<&str> = choices.map(|rule| rule.word(0)).collect();
    let is_open = names.iter().any(|name| name.contains('%'));
    let mut hosts = Vec::new();
    for name in &names {
        hosts.extend(text::hosts(context, proxy.section, name));
    }
    let backends = proxies.iter().filter(|proxy| proxy.is_backend());
    let backends = backends.filter(|proxy| is_open || names.contains(proxy.name()));
    for rule in backends.chain([proxy]).flat_map(|proxy| &proxy.rules) {
        hosts.extend(rule.condition.hosts());
        if rule.condition.has_unnamed_hosts() {
            let message =
                "only hosts with fixed names get a site, requests for others get status 421";
            context.notes.add(LeftOut, rule.line, message);
        }
    }
    let is_for_all = proxy.is_backend() || proxy.last("default_backend").is_some();
    if hosts.is_empty() || is_for_all {
        let message = "a site needs host names, requests for all others get status 421";
        context.notes.add(LeftOut, proxy.section, message);
    }
    hosts
}

/// The name of a listener and a host.
type Key = (String, String);

/// Which proxy answers for which host.
#[derive(Default)]
struct Claims<'a> {
    places: BTreeMap<Key, Place<'a>>,
    /// What 3lisx cannot do there, with the number of the proxy.
    missing: Vec<(Key, usize)>,
}

impl<'a> Claims<'a> {
    fn add(
        &mut self,
        notes: &mut Notes,
        listeners: &BTreeMap<SocketAddr, Listener>,
        proxy: usize,
        bind: &'a Bind<'a>,
        socket: SocketAddr,
        hosts: &[String],
    ) {
        let is_same_port = |l: &&Listener| {
            let address = l.address;
            address.port() == socket.port() && address.is_ipv4() == socket.is_ipv4()
        };
        let own = listeners.get(&socket);
        let listener = own.or_else(|| listeners.values().find(is_same_port));
        let Some(listener) = listener else { return };
        let is_https = listener.protocol == Protocol::Https;
        let is_possible = own.is_some() && is_https == bind.is_https;
        if !is_possible {
            let message =
                "another frontend uses this port on all addresses or with another protocol";
            notes.add(LeftOut, bind.line, message);
        }
        for host in hosts {
            let port = format!(":{}", socket.port());
            let host = host.strip_suffix(&port).unwrap_or(host);
            let key = (listener.name.clone(), host.to_owned());
            if let Err(message) = check_host(host) {
                notes.add(LeftOut, bind.line, message);
                self.missing.push((key, proxy));
                continue;
            }
            if !is_possible || self.places.contains_key(&key) {
                self.missing.push((key, proxy));
                continue;
            }
            let place = Place {
                proxy,
                bind,
                host: host.to_owned(),
                listener: listener.clone(),
            };
            self.places.insert(key, place);
        }
    }
}

/// `None` if nothing of the proxy can be used for the host.
fn answer<'a>(
    context: &mut Context<'a>,
    proxies: &'a [Proxy<'a>],
    place: &Place<'a>,
) -> Option<Group> {
    let mut answer = routes::convert(context, proxies, place);
    let mut seen = HashSet::new();
    answer.doubts.retain(|doubt| seen.insert(doubt.clone()));
    let section = proxies[place.proxy].section;
    if answer.routes.is_empty() {
        let message = format!("nothing answers requests for {:?}", place.host);
        context.notes.add(LeftOut, section, message);
        return None;
    }
    let mut certificate = None;
    if place.is_https() {
        let line = place.bind.line;
        match bind::certificate(context, place) {
            Ok(name) => certificate = Some(Source::Files(name)),
            Err(message) => answer.doubts.push(context.notes.doubt(line, &message)),
        }
        let message = "only TLS 1.3 is possible, unless the listener gets tls_profile = \
                       \"compatibility\"";
        context.notes.add(Differs, line, message);
    }
    Some(Group {
        hosts: vec![place.host.clone()],
        listeners: vec![place.listener.name.clone()],
        answer,
        certificate,
    })
}
