use std::collections::BTreeSet;

use elisx_config::{Certificate, Site};

use super::{
    Context,
    certificate::{self, Source},
    entry::EntryPoint,
    router::Router,
    routes::{self, Answer},
    tree::Node,
};
use crate::{
    Level::{LeftOut, NotNeeded},
    output::{ImportedSite, new_name},
    route::Action,
};

/// Hosts that get the same answer.
struct Group {
    hosts: Vec<String>,
    listeners: Vec<String>,
    answer: Answer,
    certificate: Option<Source>,
}

/// Also returns all hosts that Traefik knows, with the names of their listeners.
pub fn convert<'a>(
    context: &mut Context<'a>,
    entries: &[EntryPoint<'a>],
    routers: &[Router<'a>],
) -> (Vec<ImportedSite>, BTreeSet<(String, String)>) {
    let (groups, known) = answer_all(context, entries, routers);
    let has_same_host = |one: &Group, other: &Group| one.hosts == other.hosts;
    let groups = merge(groups, has_same_host, |known, new| {
        known.listeners.extend(new.listeners);
    });
    let has_same_listeners = |one: &Group, other: &Group| one.listeners == other.listeners;
    let groups = merge(groups, has_same_listeners, |known, new| {
        known.hosts.extend(new.hosts);
    });

    let mut names = Vec::new();
    let sites = groups.into_iter().map(|group| {
        let name = new_name(&group.hosts[0], names.iter().map(String::as_str));
        names.push(name.clone());
        site(context, name, group)
    });
    (sites.collect(), known)
}

/// Puts groups with the same content together if `fits` agrees.
fn merge(
    groups: Vec<Group>,
    fits: impl Fn(&Group, &Group) -> bool,
    join: impl Fn(&mut Group, Group),
) -> Vec<Group> {
    let mut result: Vec<Group> = Vec::new();
    for group in groups {
        let is_same = |known: &&mut Group| {
            known.answer == group.answer
                && known.certificate == group.certificate
                && fits(known, &group)
        };
        match result.iter_mut().find(is_same) {
            Some(known) => join(known, group),
            None => result.push(group),
        }
    }
    result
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
                    routes::arrange(context, entry, host, &own)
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

fn site(context: &mut Context, name: String, group: Group) -> ImportedSite {
    let Answer {
        routes,
        settings,
        doubts,
    } = group.answer;
    let certificate = group.certificate.map(|source| match source {
        Source::Files(name) => name,
        Source::Automatic => automatic(context, &group.hosts[0]),
    });
    let routes = routes.into_iter();
    let site = Site {
        name: Some(name),
        hosts: group.hosts,
        listeners: group.listeners,
        certificate,
        limit: settings.limit,
        max_body_mib: settings.max_body_mib,
        headers: settings.headers,
        routes: routes.map(|(path, action)| action.route(path)).collect(),
    };
    ImportedSite { site, doubts }
}

/// A new certificate that 3lisx obtains.
fn automatic(context: &mut Context, host: &str) -> String {
    let used = context.certificates.iter().map(|c| c.name.as_str());
    let name = new_name(host, used);
    context.certificates.push(Certificate {
        name: name.clone(),
        chain: None,
        key: None,
        acme: true,
    });
    name
}
