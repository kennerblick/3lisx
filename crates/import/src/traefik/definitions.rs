use std::collections::BTreeMap;

use super::{Source, tree::Node};
use crate::note::Place;

/// What the files define by name.
#[derive(Default)]
pub struct Definitions<'a> {
    pub entry_points: Named<'a>,
    pub resolvers: Named<'a>,
    pub middlewares: Named<'a>,
    pub services: Named<'a>,
    pub tls_options: Named<'a>,
    pub certificates: Vec<&'a Node>,
}

pub struct Definition<'a> {
    pub node: &'a Node,
    /// All containers with this definition.
    pub containers: Vec<&'a str>,
}

/// By name and provider, because a file and a container can use the same name.
#[derive(Default)]
pub struct Named<'a>(BTreeMap<(&'a str, &'static str), Definition<'a>>);

impl<'a> Definitions<'a> {
    pub fn collect(sources: &'a [Source]) -> Result<Self, String> {
        let mut all = Self::default();
        for source in sources {
            let root = &source.root;
            if source.container.is_none() {
                all.entry_points.add(source, root.get("entryPoints"))?;
                all.resolvers
                    .add(source, root.get("certificatesResolvers"))?;
            }
            all.middlewares
                .add(source, root.find(&["http", "middlewares"]))?;
            all.services.add(source, root.find(&["http", "services"]))?;
            let Some(tls) = root.get("tls") else {
                continue;
            };
            all.tls_options.add(source, tls.get("options"))?;
            let certificates = tls.get("certificates").map(Node::elements);
            let usual = tls.find(&["stores", "default", "defaultCertificate"]);
            for node in certificates.unwrap_or_default().into_iter().chain(usual) {
                node.use_it();
                if !all.certificates.iter().any(|known| known.is_same(node)) {
                    all.certificates.push(node);
                }
            }
        }
        Ok(all)
    }
}

impl<'a> Named<'a> {
    fn add(&mut self, source: &'a Source, group: Option<&'a Node>) -> Result<(), String> {
        for (name, node) in group.map(Node::entries).unwrap_or_default() {
            let key = (name.as_str(), source.provider);
            let known = self.0.entry(key).or_insert_with(|| Definition {
                node,
                containers: Vec::new(),
            });
            if !known.node.is_same(node) {
                let (file, line) = (known.node.file(), known.node.line());
                let message = format!("{name:?} is already defined differently at {file}:{line}");
                return Err(node.problem(&message));
            }
            // Only the first one counts, so the others need no notes.
            if !std::ptr::eq(known.node, node) {
                node.use_all();
            }
            known.containers.extend(source.container.as_deref());
        }
        Ok(())
    }

    pub fn all(&self) -> Vec<(&'a str, &'a Node)> {
        let definitions = self.0.iter();
        definitions
            .map(|((name, _), found)| (*name, found.node))
            .collect()
    }

    /// Names can end with their provider, as in `auth@file`.
    pub fn find_all(&self, name: &str, provider: &str) -> Option<&Definition<'a>> {
        let (name, provider) = name.split_once('@').unwrap_or((name, provider));
        let mut definitions = self.0.iter();
        let found = definitions.find(|(key, _)| **key == (name, provider));
        found.map(|(_, definition)| definition)
    }

    /// The definition and its provider, where names inside start from.
    pub fn find(&self, name: &str, provider: &str) -> Option<(&'a Node, &'static str)> {
        let (name, provider) = name.split_once('@').unwrap_or((name, provider));
        let mut definitions = self.0.iter();
        let found = definitions.find(|(key, _)| **key == (name, provider));
        found.map(|((_, provider), definition)| (definition.node, *provider))
    }

    pub fn find_anywhere(&self, name: &str) -> Vec<&'a Node> {
        let all = self.all().into_iter();
        all.filter(|(known, _)| *known == name)
            .map(|(_, node)| node)
            .collect()
    }
}
