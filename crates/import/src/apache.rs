//! `parser` splits a file into lines, `reader` puts all files together and decides which
//! conditions are true. `hosts` finds out who serves which name. `server` collects what
//! counts for a virtual host, with the help of `section`, `access` and `pattern`. `routes`
//! follows a request through `rewrite`, `proxy`, `target` and `files`, and `tls` finds the
//! certificate. `known` contains what 3lisx can do without.

mod access;
mod files;
mod headers;
mod hosts;
mod known;
mod parser;
mod pattern;
mod proxy;
mod reader;
mod rewrite;
mod routes;
mod section;
mod server;
mod target;
#[cfg(test)]
mod tests;
mod tls;

use std::{
    collections::{BTreeSet, HashMap},
    env,
    net::SocketAddr,
    path::{self, Path, PathBuf},
};

use elisx_config::{Certificate, Listener, Protocol, Upstream};
use files::Content;
use hosts::{Bound, Claims, Sockets};
use reader::{Reader, Variables};
use server::Server;

use crate::{
    Import,
    Level::{Differs, LeftOut},
    budget::Budget,
    directive::Directive,
    disk::Disk,
    group::{self, Group},
    note::Notes,
    output::{Parts, listeners},
};

/// What all sites share.
struct Context<'a> {
    notes: Notes,
    disk: Disk<'a>,
    /// `ServerRoot`, where relative names of files start.
    directory: PathBuf,
    /// Directories that have been looked up.
    contents: HashMap<String, Content>,
    upstreams: Vec<Upstream>,
    certificates: Vec<Certificate>,
    /// The one for automatic certificates.
    authority: Option<String>,
}

/// A host of a site on one listener.
struct Place {
    host: String,
    listener: Listener,
}

impl Place {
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

/// Reads `httpd.conf` or `apache2.conf` and everything that it includes. Apache does not have
/// to be installed. Also looks into the directories of the websites.
pub fn import(path: &Path) -> Result<Import, String> {
    let path = path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let name = path.display().to_string();
    let budget = Budget::default();
    let disk = Disk::Real(&budget);
    let text = disk.read(&path)?;
    let directory = path.parent().unwrap_or(&path);
    let variables = |name: &str| env::var(name).ok();
    convert(&name, &text, directory, &variables, disk)
}

/// Translates the first of these files, which are given as name and content. It can include
/// the others.
pub fn import_files(files: &[(&str, &str)]) -> Result<Import, String> {
    let (name, text) = files.first().ok_or("a file is missing")?;
    let directory = Path::new(name).parent().unwrap_or(Path::new("/"));
    let budget = Budget::default();
    convert(name, text, directory, &|_| None, Disk::Held(files, &budget))
}

/// Translates a single text. `files` are all files that exist, directories end with a slash.
pub fn import_text(text: &str, files: &[&str]) -> Result<Import, String> {
    let directory = Path::new("/etc/apache2");
    convert(
        "apache2.conf",
        text,
        directory,
        &|_| None,
        Disk::Listed(files),
    )
}

fn convert(
    name: &str,
    text: &str,
    directory: &Path,
    variables: Variables,
    disk: Disk,
) -> Result<Import, String> {
    let mut notes = Notes::default();
    let mut reader = Reader::new(&mut notes, variables, disk, directory.into());
    let mut outside = Directive::new(name.into(), 1, "settings outside of virtual hosts".into());
    outside.block = Some(reader.read(name, text)?);
    let doubts = std::mem::take(&mut reader.doubts);
    let mut context = Context {
        directory: std::mem::take(&mut reader.directory),
        notes,
        disk,
        contents: HashMap::new(),
        upstreams: Vec::new(),
        certificates: Vec::new(),
        authority: None,
    };

    let servers = bind(&mut context.notes, &outside);
    let sockets = servers.iter().flat_map(|bound| {
        let sockets = bound.sockets.iter();
        sockets.map(|socket| (*socket, bound.is_https))
    });
    let listeners = listeners(sockets);
    let claims = Claims::collect(&mut context.notes, &servers, &listeners);
    let mut groups = Vec::new();
    for (key, (bound, listener)) in &claims.hosts {
        let place = Place {
            host: key.1.clone(),
            listener: (*listener).clone(),
        };
        let Some(mut group) = answer(&mut context, &bound.server, &place) else {
            continue;
        };
        group.answer.doubts.extend(claims.doubts.get(key).cloned());
        group.answer.doubts.extend(doubts.iter().cloned());
        groups.push(group);
    }
    let hosts = claims.hosts.keys().chain(&claims.missing).cloned();
    let parts = Parts {
        logins: Vec::new(),
        sites: group::sites(groups, &mut context.certificates),
        listeners: listeners.values().cloned().collect(),
        certificates: context.certificates,
        upstreams: context.upstreams,
        hosts: hosts.collect(),
        authority: context.authority,
    };
    parts.into_import(name, context.notes)
}

/// All virtual hosts with their addresses, and at last the settings outside of them.
fn bind<'a>(notes: &mut Notes, outside: &'a Directive) -> Vec<Bound<'a>> {
    let main = outside.children();
    let all = Sockets::collect(notes, main);
    let mut servers: Vec<Bound> = Vec::new();
    let mut add =
        |notes: &mut Notes, server: Server<'a>, sockets: Vec<SocketAddr>| match tls::is_https(
            &server,
        ) {
            Ok(is_https) => servers.push(Bound {
                server,
                is_https,
                sockets,
            }),
            Err((line, message)) => notes.add(LeftOut, line, message),
        };
    let mut used = BTreeSet::new();
    for line in outside.named("<virtualhost>") {
        let sockets = all.of_host(notes, line);
        used.extend(sockets.iter().copied());
        let server = Server::read(notes, line, main);
        add(notes, server, sockets);
    }
    let sockets = all.others(&used);
    let serves = ["documentroot", "proxypass", "redirect"];
    let mut lines = main.iter();
    if !sockets.is_empty() && lines.any(|line| serves.contains(&&*line.name)) {
        let server = Server::read(notes, outside, &[]);
        add(notes, server, sockets);
    }
    servers
}

/// `None` if nothing of the server can be used for the host.
fn answer<'a>(context: &mut Context<'a>, server: &Server<'a>, place: &Place) -> Option<Group> {
    let mut answer = routes::convert(context, server, place);
    if answer.routes.is_empty() {
        let message = format!("nothing answers requests for {:?}", place.host);
        context.notes.add(LeftOut, server.line, message);
        return None;
    }
    let mut certificate = None;
    if place.is_https() {
        match tls::certificate(context, server, place) {
            Ok(source) => certificate = Some(source),
            Err((line, message)) => answer.doubts.push(context.notes.doubt(line, &message)),
        }
        let message = "only TLS 1.3 is possible, unless the listener gets tls_profile = \
                       \"compatibility\"";
        context.notes.add(Differs, server.line, message);
    }
    Some(Group {
        hosts: vec![place.host.clone()],
        listeners: vec![place.listener.name.clone()],
        answer,
        certificate,
    })
}
