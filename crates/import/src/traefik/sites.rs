use std::collections::BTreeSet;

use super::{Context, certificate, entry::EntryPoint, router::Router, routes, tree::Node};
use crate::{
    Level::{LeftOut, NotNeeded},
    arrange::Answer,
    certificate::Source,
    group::{self, Group},
    output::ImportedSite,
    route::Action,
};

/// Also returns all hosts that Traefik knows, with the names of their listeners.
pub fn convert<'a>(
    context: &mut Context<'a>,
    entries: &[EntryPoint<'a>],
    routers: &[Router<'a>],
) -> (Vec<ImportedSite>, BTreeSet<(String, String)>) {
    let (groups, known) = answer_all(context, entries, routers);
    (group::sites(groups, &mut context.certificates), known)
}

fn answer_all<'a>(
    context: &mut Context<'a>,
    entries: &[EntryPoint<'a>],
    routers: &[Router<'a>],
) -> (Vec<Group>, BTreeSet<(String, String)>) {
    let hosts: BTreeSet<&str> = routers.iter().flat_map(Router::hosts).collect();
    if hosts.is_empty() {
        let message = "a site needs host names, requests for all others get status 421";
        for router in routers {
            context.notes.add(LeftOut, router.node, message);
            router.node.use_all();
        }
    }
    let mut groups = Vec::new();
    let mut known = BTreeSet::new();
    for host in hosts {
        for entry in entries {
            let is_for = |router: &&Router| {
                let is_for_host = router.cases.iter().any(|case| case.is_for(host));
                is_for_host && router.is_for(entry.name, entry.is_default)
            };
            let mut own: Vec<&Router> = routers.iter().filter(is_for).collect();
            let mut answer = match &entry.redirect {
                Some((_, target)) => {
                    for router in &own {
                        let message = format!("{:?} redirects before", entry.name);
                        context.notes.add(NotNeeded, router.node, message);
                    }
                    Answer {
                        routes: vec![("/".into(), Action::Redirect(target.clone()))],
                        ..Answer::default()
                    }
                }
                None => {
                    own.retain(|router| router.tls(entry).is_some() == entry.is_https());
                    if own.is_empty() {
                        continue;
                    }
                    routes::convert(context, entry, host, &own)
                }
            };
            let listener = entry.listener.name.clone();
            known.insert((listener.clone(), host.to_owned()));
            if answer.routes.is_empty() {
                let message = format!("{host:?} is missing on {:?}", entry.name);
                context.notes.add(LeftOut, own[0].node, message);
                continue;
            }
            let certificate = certificate(context, entry, &own, host, &mut answer);
            groups.push(Group {
                hosts: vec![host.to_owned()],
                listeners: vec![listener],
                answer,
                certificate,
            });
        }
    }
    (groups, known)
}

fn certificate<'a>(
    context: &mut Context<'a>,
    entry: &EntryPoint<'a>,
    routers: &[&Router<'a>],
    host: &str,
    answer: &mut Answer,
) -> Option<Source> {
    if !entry.is_https() {
        return None;
    }
    let tls: Vec<&Node> = match routers {
        [] => entry.tls.into_iter().collect(),
        _ => routers.iter().filter_map(|r| r.tls(entry)).collect(),
    };
    let place = routers.first().map(|router| router.node).or(entry.tls)?;
    match certificate::find(context, &tls, place, host) {
        Ok(certificate) => Some(certificate),
        Err((place, message)) => {
            answer.doubts.push(context.notes.doubt(place, &message));
            None
        }
    }
}
