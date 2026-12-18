//! `yaml`, `toml` and `compose` read files into a `tree` of settings, `definitions` finds
//! the named ones in it. `entry` translates entry points, `router` a router with the help
//! of `rule`, `middleware` and `service`. `routes` decides what can stay for a host, and
//! `certificate` finds its certificate. `sites` puts everything together. `known` contains what 3lisx can do without.

mod certificate;
mod compose;
mod definitions;
mod entry;
mod known;
mod middleware;
mod regex;
mod router;
mod routes;
mod rule;
mod service;
mod sites;
#[cfg(test)]
mod tests;
mod toml;
mod tree;
mod yaml;

use std::{fs, path::Path, sync::Arc};

use definitions::Definitions;
use elisx_config::{Certificate, Upstream};
use tree::Node;

use crate::{Import, note::Notes, output::Parts};

/// A file or the labels of a container.
struct Source {
    root: Node,
    /// What Traefik adds to names, as in `auth@file`.
    provider: &'static str,
    container: Option<String>,
}

impl Source {
    fn of_files(root: Node) -> Self {
        Self {
            root,
            provider: "file",
            container: None,
        }
    }

    fn of_container(root: Node, name: &str) -> Self {
        Self {
            root,
            provider: "docker",
            container: Some(name.to_owned()),
        }
    }
}

/// Why something is left out, and the setting that is the reason.
type Refusal<'a> = (&'a Node, String);

/// What all sites share.
struct Context<'a> {
    notes: Notes,
    definitions: Definitions<'a>,
    upstreams: Vec<Upstream>,
    certificates: Vec<Certificate>,
    /// The one for automatic certificates.
    authority: Option<String>,
}

/// Reads files of Traefik and Compose. Neither Traefik nor Docker have to be installed.
pub fn import(paths: &[&Path]) -> Result<Import, String> {
    let read = |path: &&Path| {
        let name = path.display().to_string();
        let content = fs::read(path).map_err(|e| format!("cannot read {name}: {e}"))?;
        Ok((name, String::from_utf8_lossy(&content).into_owned()))
    };
    let files = paths.iter().map(read).collect::<Result<Vec<_>, String>>()?;
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (&**n, &**t)).collect();
    import_texts(&files)
}

/// Translates files that are given as name and content.
pub fn import_texts(files: &[(&str, &str)]) -> Result<Import, String> {
    let mut notes = Notes::default();
    let mut sources = Vec::new();
    for (name, text) in files {
        sources.extend(read(&mut notes, name, text)?);
    }
    let names: Vec<&str> = files.iter().map(|(name, _)| *name).collect();
    convert(notes, &sources, &names.join(", "))
}

fn read(notes: &mut Notes, name: &str, text: &str) -> Result<Vec<Source>, String> {
    let file: Arc<str> = name.into();
    let mut root = match name.to_ascii_lowercase().ends_with(".toml") {
        true => toml::parse(&file, text)?,
        false => yaml::parse(&file, text)?,
    };
    root.name(String::new())?;
    if root.get("apiVersion").is_some() {
        return Err(format!("{name}: files of Kubernetes are not supported"));
    }
    if root.get("services").is_some() {
        return compose::read(notes, &root);
    }
    root.check_names()?;
    Ok(vec![Source::of_files(root)])
}

fn convert(notes: Notes, sources: &[Source], names: &str) -> Result<Import, String> {
    let mut context = Context {
        notes,
        definitions: Definitions::collect(sources)?,
        upstreams: Vec::new(),
        certificates: Vec::new(),
        authority: None,
    };
    let exposed = exposed_by_default(sources);
    let mut routers = Vec::new();
    for source in sources {
        routers.extend(router::collect(&mut context, source, exposed));
    }
    routers.sort_by_key(|router| std::cmp::Reverse(router.priority));

    let entries = context.definitions.entry_points.all();
    if entries.is_empty() {
        let message = "there are no entry points, also name the file with the static \
                       configuration of Traefik or the Compose file that starts it";
        return Err(message.into());
    }
    let uses_tls = |name: &str, is_default| routers.iter().any(|r| r.uses_tls(name, is_default));
    let entries = entry::collect(&mut context.notes, &entries, uses_tls);
    for router in &routers {
        router.explain_entry_points(&mut context, &entries);
    }

    let (sites, hosts) = sites::convert(&mut context, &entries, &routers);
    for source in sources {
        known::explain_rest(&mut context.notes, &source.root);
    }
    let parts = Parts {
        logins: Vec::new(),
        listeners: entries.into_iter().map(|entry| entry.listener).collect(),
        certificates: context.certificates,
        upstreams: context.upstreams,
        sites,
        hosts,
        authority: context.authority,
    };
    parts.into_import(names, context.notes)
}

fn exposed_by_default(sources: &[Source]) -> bool {
    let roots = sources.iter().filter(|s| s.container.is_none());
    let mut settings = roots.flat_map(|source| {
        let docker = ["docker", "swarm"].map(|name| ["providers", name, "exposedByDefault"]);
        docker.map(|path| source.root.find(&path))
    });
    !settings.any(|setting| setting.is_some_and(|node| !node.is_on()))
}
