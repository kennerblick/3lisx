//! `parser` splits a file into settings, `include` puts all files together. `server`
//! translates a site with the help of `listen`, `location`, `redirect` and `upstream`, and
//! `routes` decides what can stay. `scope` contains what inner blocks inherit, `known` the
//! settings that 3lisx can do without.

mod include;
mod known;
mod listen;
mod location;
mod parser;
mod redirect;
mod routes;
mod scope;
mod server;
#[cfg(test)]
mod tests;
mod upstream;

use std::{
    collections::{HashMap, HashSet},
    path::{self, Path},
};

use elisx_config::Certificate;
use listen::Listeners;
use parser::Directive;
use scope::{Place, Scope};
use upstream::Upstreams;

use crate::{
    Import, Level, Note,
    output::{ImportedSite, Parts, new_name},
};

/// Reads `nginx.conf` and everything that it includes. NGINX does not have to be installed.
pub fn import(path: &Path) -> Result<Import, String> {
    let path = path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let directory = path.parent().unwrap_or(&path);
    let directives = include::read(&path, directory)?;
    let directory = directory.display().to_string();
    convert(&directives, &path.display().to_string(), directory)
}

/// Translates a single text. Files that it includes are not read.
pub fn import_text(text: &str) -> Result<Import, String> {
    let file = "nginx.conf";
    convert(&parser::parse(file, text)?, file, "/etc/nginx".into())
}

/// What all sites share.
#[derive(Default)]
struct Context {
    notes: Notes,
    /// Relative names of certificates start here.
    directory: String,
    listeners: Listeners,
    upstreams: Upstreams,
    certificates: Vec<Certificate>,
    /// Requests per second that `limit_req_zone` allows, by name.
    rates: HashMap<String, u32>,
    /// Listeners with the hosts that they already serve.
    hosts: HashSet<(String, String)>,
    site_names: Vec<String>,
}

fn convert(directives: &[Directive], source: &str, directory: String) -> Result<Import, String> {
    let mut context = Context {
        directory,
        ..Context::default()
    };
    let mut outside = Scope::default();
    for setting in directives {
        match setting.name.as_str() {
            "http" => {}
            "mail" | "stream" => {
                let message = "3lisx only serves websites";
                context.notes.add(Level::LeftOut, setting, message);
            }
            _ => outside.apply(&mut context, setting, Place::Outer),
        }
    }
    let mut sites = Vec::new();
    for http in directives.iter().filter(|d| d.name == "http") {
        sites.extend(convert_http(&mut context, http, &outside));
    }

    let mut notes = context.notes;
    let parts = Parts {
        listeners: context.listeners.into_parts(),
        certificates: context.certificates,
        upstreams: context.upstreams.into_parts(&mut notes),
        sites,
    };
    let active = parts.sites.iter().filter(|site| site.doubts.is_empty());
    let active_sites = active.count();
    Ok(Import {
        text: parts.write(source)?,
        notes: notes.sorted(),
        active_sites,
        inactive_sites: parts.sites.len() - active_sites,
    })
}

fn convert_http(context: &mut Context, http: &Directive, outside: &Scope) -> Vec<ImportedSite> {
    for zone in http.named("limit_req_zone") {
        scope::define_rate(context, zone);
    }
    for upstream in http.named("upstream") {
        context.upstreams.define(&mut context.notes, upstream);
    }
    context.listeners = Listeners::collect(http.named("server"));
    let done = ["limit_req_zone", "upstream", "server"];
    let settings = http.children().iter();
    let settings = settings.filter(|s| !done.contains(&s.name.as_str()));
    let scope = outside.enter(context, settings, Place::Outer);
    http.named("server")
        .filter_map(|server| server::convert(context, server, &scope))
        .collect()
}

impl Context {
    /// The name of a certificate. Several sites can use the same one.
    fn certificate(&mut self, host: &str, chain: &str, key: &str) -> String {
        let absolute = |file: &str| match file.starts_with('/') {
            true => file.to_owned(),
            false => format!("{}/{file}", self.directory),
        };
        let (chain, key) = (Some(absolute(chain)), Some(absolute(key)));
        let mut known = self.certificates.iter();
        if let Some(known) = known.find(|c| c.chain == chain && c.key == key) {
            return known.name.clone();
        }
        let name = new_name(host, self.certificates.iter().map(|c| c.name.as_str()));
        self.certificates.push(Certificate {
            name: name.clone(),
            chain,
            key,
            acme: false,
        });
        name
    }
}

#[derive(Default)]
struct Notes(Vec<Note>);

impl Notes {
    fn add(&mut self, level: Level, setting: &Directive, message: impl Into<String>) {
        self.0.push(Note {
            level,
            file: setting.file.clone(),
            line: setting.line,
            setting: setting.name.clone(),
            message: message.into(),
        });
    }

    /// The most important ones first. A file that is included several times gets its notes
    /// only once.
    fn sorted(mut self) -> Vec<Note> {
        let mut seen = HashSet::new();
        self.0.retain(|note| {
            seen.insert((
                note.file.clone(),
                note.line,
                note.setting.clone(),
                note.message.clone(),
            ))
        });
        self.0.sort_by_key(|note| note.level);
        self.0
    }
}
