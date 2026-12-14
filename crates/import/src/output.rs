use std::{
    collections::{BTreeMap, BTreeSet},
    iter::once,
    slice::from_ref,
};

use elisx_config::{Certificate, Listener, SCHEMA_VERSION, Site, Upstream};
use serde::Serialize;

pub struct ImportedSite {
    pub site: Site,
    /// Why it must not become active before somebody has looked at it.
    pub doubts: Vec<String>,
}

#[derive(Default)]
pub struct Parts {
    pub listeners: Vec<Listener>,
    pub certificates: Vec<Certificate>,
    pub upstreams: Vec<Upstream>,
    pub sites: Vec<ImportedSite>,
}

/// The names of all parts that some sites use.
struct Used<'a> {
    listeners: BTreeSet<&'a str>,
    certificates: BTreeSet<&'a str>,
    upstreams: BTreeSet<&'a str>,
}

impl Parts {
    /// Sites with doubts are commented out, and so is everything that only they use.
    pub fn write(&self, source: &str) -> Result<String, String> {
        let all = self.used_by(|_| true);
        let active = self.used_by(|site| site.doubts.is_empty());
        let mut text = format!(
            "# Imported from {}. Read the notes of the import before you use this.\n\
             version = {SCHEMA_VERSION}\n",
            source.escape_debug()
        );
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
        for ImportedSite { site, doubts } in &self.sites {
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

    fn used_by(&self, choose: impl Fn(&ImportedSite) -> bool) -> Used<'_> {
        let sites = || {
            let chosen = self.sites.iter().filter(|site| choose(site));
            chosen.map(|imported| &imported.site)
        };
        let routes = sites().flat_map(|site| &site.routes);
        Used {
            listeners: sites()
                .flat_map(|site| site.listeners.iter().map(String::as_str))
                .collect(),
            certificates: sites()
                .filter_map(|site| site.certificate.as_deref())
                .collect(),
            upstreams: routes
                .filter_map(|route| route.upstream.as_deref())
                .collect(),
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
    text.push('\n');
    for line in table.lines() {
        if !active {
            text.push_str(if line.is_empty() { "#" } else { "# " });
        }
        text.push_str(line);
        text.push('\n');
    }
    Ok(())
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
