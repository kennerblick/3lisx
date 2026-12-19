//! `parser` splits a file into settings, `include` puts all files together. `server`
//! translates a site with the help of `listen`, `location`, `redirect`, `script` and
//! `upstream`. `routes` collects the locations, `arrange` decides what can stay. `login` translates `auth_request`, `log` the logs.
//! `scope` contains what inner blocks inherit, `known` the settings that 3lisx can do without.

mod arrange;
mod ending;
mod include;
mod known;
mod listen;
mod location;
mod log;
mod login;
mod parser;
mod redirect;
mod routes;
mod scope;
mod script;
mod server;
#[cfg(test)]
mod tests;
mod upstream;

use std::{
    collections::{BTreeSet, HashMap},
    path::{self, Path},
};

use elisx_config::{Certificate, Login};
use listen::Listeners;
use scope::{Place, Scope};
use upstream::Upstreams;

use crate::{
    Import, Level,
    budget::Budget,
    certificate::certificate_for,
    directive::Directive,
    disk::Disk,
    note::Notes,
    output::{ImportedSite, Parts},
};

/// Reads `nginx.conf` and everything that it includes. NGINX does not have to be installed.
pub fn import(path: &Path) -> Result<Import, String> {
    let path = path::absolute(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let directory = path.parent().unwrap_or(&path);
    import_from(Disk::Real(&Budget::default()), &path, directory)
}

/// Translates the first of these files, which are given as name and content. It can include
/// the others.
pub fn import_files(files: &[(&str, &str)]) -> Result<Import, String> {
    let (first, _) = files.first().ok_or("a file is missing")?;
    let path = Path::new(first);
    let directory = path.parent().unwrap_or(path);
    import_from(Disk::Held(files, &Budget::default()), path, directory)
}

fn import_from(disk: Disk, path: &Path, directory: &Path) -> Result<Import, String> {
    let directives = include::read(disk, path, directory)?;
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
    logins: Vec<Login>,
    /// The one that is being translated.
    server: Option<Directive>,
    /// Requests per second that `limit_req_zone` allows, by name.
    rates: HashMap<String, u32>,
    logs: log::Files,
    /// Listeners with the hosts that they already serve.
    hosts: BTreeSet<(String, String)>,
    site_names: Vec<String>,
}

fn convert(directives: &[Directive], source: &str, directory: String) -> Result<Import, String> {
    let mut context = Context {
        directory,
        ..Context::default()
    };
    let names = || directives.iter().map(|d| d.name.as_str());
    if !names().any(|name| name == "http") && names().any(|name| name == "server") {
        return Err(format!(
            "{source} is only a part of a configuration, name the file with \"http {{ }}\", usually nginx.conf"
        ));
    }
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
        logins: context.logins,
        sites,
        hosts: context.hosts,
        authority: None,
    };
    parts.into_import(source, notes)
}

fn convert_http(context: &mut Context, http: &Directive, outside: &Scope) -> Vec<ImportedSite> {
    for zone in http.named("limit_req_zone") {
        scope::define_rate(context, zone);
    }
    for format in http.named("log_format") {
        context.logs.define_format(format);
    }
    for upstream in http.named("upstream") {
        context.upstreams.define(&mut context.notes, upstream);
    }
    context.listeners = Listeners::collect(http.named("server"));
    let done = ["limit_req_zone", "log_format", "upstream", "server"];
    let settings = http.children().iter();
    let settings = settings.filter(|s| !done.contains(&s.name.as_str()));
    let mut scope = outside.enter(context, settings, Place::Outer);
    log::set_default(context, http, &mut scope);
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
        certificate_for(&mut self.certificates, host, chain, key)
    }
}
