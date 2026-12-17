use super::{
    Context, Refusal, Source, certificate,
    entry::EntryPoint,
    known::refuse_unknown,
    middleware::{self, Visit},
    rule::{self, Case, Hosts},
    service,
    tree::{Node, Value},
};
use crate::{
    Level::{LeftOut, NotNeeded},
    arrange::Settings,
    route::Action,
};

/// Other settings are known or lead to a refusal.
const TRANSLATED: [&str; 7] = [
    "entryPoints",
    "middlewares",
    "priority",
    "rule",
    "ruleSyntax",
    "service",
    "tls",
];

pub struct Router<'a> {
    pub name: &'a str,
    pub node: &'a Node,
    pub provider: &'static str,
    /// Names of the services that its container defines.
    pub own_services: Vec<&'a str>,
    pub cases: Vec<Case>,
    /// The router with the highest one gets a request.
    pub priority: i64,
    entry_points: Vec<&'a str>,
    tls: Option<&'a Node>,
}

/// All routers of a source that Traefik would use.
pub fn collect<'a>(
    context: &mut Context<'a>,
    source: &'a Source,
    exposed_by_default: bool,
) -> Vec<Router<'a>> {
    let root = &source.root;
    let enabled = root.get("enable");
    if source.container.is_some() && !enabled.map_or(exposed_by_default, Node::is_true) {
        root.use_all();
        let place = enabled.unwrap_or(root);
        let message = "Traefik does not use this container";
        context.notes.add(NotNeeded, place, message);
        return Vec::new();
    }
    let entries = |path| root.find(path).map(Node::entries).unwrap_or_default();
    let own_services: Vec<&str> = match source.container {
        Some(_) => {
            let services = entries(&["http", "services"]).iter();
            services.map(|(name, _)| name.as_str()).collect()
        }
        None => Vec::new(),
    };
    let routers = entries(&["http", "routers"]);
    if let Some(enabled) = enabled.filter(|_| routers.is_empty()) {
        let message = "it has no router, and 3lisx does not use the names that Traefik makes up";
        context.notes.add(LeftOut, enabled, message);
    }
    let read = |(name, node): &'a (String, Node)| {
        read(context, name, node, source.provider, own_services.clone())
    };
    routers.iter().filter_map(read).collect()
}

fn read<'a>(
    context: &mut Context<'a>,
    name: &'a str,
    node: &'a Node,
    provider: &'static str,
    own_services: Vec<&'a str>,
) -> Option<Router<'a>> {
    node.use_it();
    // What these contain is looked at later, if the router is used at all.
    for name in TRANSLATED {
        node.get(name);
    }
    let rule = node.get("rule");
    let Some(text) = rule.and_then(Node::text) else {
        let message = "it has no rule, and 3lisx does not use the names that Traefik makes up";
        context.notes.add(LeftOut, node, message);
        node.use_all();
        return None;
    };
    let cases = rule::parse(text).unwrap_or(vec![Case::unknown()]);
    if cases.iter().any(|case| case.is_partial) {
        let message = "only Host, Path and PathPrefix with fixed values are possible";
        context.notes.add(LeftOut, rule.unwrap_or(node), message);
    }
    let priority = node.get("priority").and_then(Node::text);
    let priority = priority.and_then(|text| text.parse::<i64>().ok());
    let usual = i64::try_from(text.len()).unwrap_or(i64::MAX);
    Some(Router {
        name,
        node,
        provider,
        own_services,
        cases,
        priority: priority.filter(|number| *number != 0).unwrap_or(usual),
        entry_points: node.get("entryPoints").map(Node::texts).unwrap_or_default(),
        tls: node.get("tls").filter(|tls| tls.is_on()),
    })
}

impl<'a> Router<'a> {
    pub fn hosts(&self) -> impl Iterator<Item = &str> {
        self.cases.iter().filter_map(|case| match &case.hosts {
            Hosts::One(host) => Some(host.as_str()),
            Hosts::All => None,
        })
    }

    /// Whether it has its own settings for HTTPS and is for this entry point.
    pub fn uses_tls(&self, entry: &str, is_default: bool) -> bool {
        self.tls.is_some() && self.is_for(entry, is_default)
    }

    pub fn is_for(&self, entry: &str, is_default: bool) -> bool {
        self.entry_points.contains(&entry) || (self.entry_points.is_empty() && is_default)
    }

    /// Its settings for TLS there. They replace those of the entry point.
    pub fn tls(&self, entry: &EntryPoint<'a>) -> Option<&'a Node> {
        self.tls.or(entry.tls)
    }

    pub fn explain_entry_points(&self, context: &mut Context<'a>, entries: &[EntryPoint]) {
        let names = self.node.get("entryPoints");
        for name in &self.entry_points {
            if !entries.iter().any(|entry| entry.name == *name) {
                let message = format!("the files do not define {name:?}, or it cannot be used");
                context
                    .notes
                    .add(LeftOut, names.unwrap_or(self.node), message);
            }
        }
        // Its note says why, so its other settings need none.
        if !entries
            .iter()
            .any(|entry| self.is_for(entry.name, entry.is_default))
        {
            self.node.use_all();
        }
        for entry in entries {
            let is_https = self.tls(entry).is_some();
            if self.is_for(entry.name, entry.is_default)
                && entry.redirect.is_none()
                && is_https != entry.is_https()
            {
                let (own, other) = if is_https {
                    ("HTTPS", "HTTP")
                } else {
                    ("HTTP", "HTTPS")
                };
                let message = format!(
                    "{:?} becomes a listener for {other}, so {own} is not possible there",
                    entry.name
                );
                context.notes.add(LeftOut, self.node, message);
            }
        }
    }

    /// What it does with requests for this host.
    pub fn convert(
        &self,
        context: &mut Context<'a>,
        entry: &EntryPoint<'a>,
        host: &str,
    ) -> Result<(Action, Settings), Refusal<'a>> {
        if let Some(unknown) = refuse_unknown(self.node, &TRANSLATED) {
            return Err((unknown, "3lisx has nothing that corresponds to it".into()));
        }
        if let Some(tls) = self.tls(entry) {
            certificate::check_options(context, tls, self.provider)?;
        }
        let visit = Visit {
            is_https: entry.is_https(),
            port: entry.listener.address.port(),
            host,
        };
        let mut settings = Settings::default();
        let lists = [entry.middlewares, self.node.get("middlewares")];
        for list in lists.into_iter().flatten() {
            if matches!(list.value, Value::Map(_)) && list.texts().is_empty() {
                continue;
            }
            let target = middleware::apply(context, list, self.provider, &visit, &mut settings)?;
            if let Some(target) = target {
                return Ok((Action::Redirect(target), settings));
            }
        }
        let upstream = service::convert(context, self)?;
        Ok((Action::Upstream(upstream), settings))
    }
}
