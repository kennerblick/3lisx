use elisx_config::{Certificate, Site};

use crate::{
    arrange::Answer,
    certificate::{Source, automatic},
    output::{ImportedSite, new_name},
};

/// Hosts that get the same answer.
pub struct Group {
    pub hosts: Vec<String>,
    pub listeners: Vec<String>,
    pub answer: Answer,
    pub certificate: Option<Source>,
}

/// Turns groups into sites. Those with the same content share one.
pub fn sites(groups: Vec<Group>, certificates: &mut Vec<Certificate>) -> Vec<ImportedSite> {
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
        site(certificates, name, group)
    });
    sites.collect()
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

fn site(certificates: &mut Vec<Certificate>, name: String, group: Group) -> ImportedSite {
    let Answer {
        routes,
        settings,
        doubts,
    } = group.answer;
    let certificate = group.certificate.map(|source| match source {
        Source::Files(name) => name,
        Source::Automatic => automatic(certificates, &group.hosts[0]),
    });
    let routes = routes.into_iter();
    let site = Site {
        login: None,
        name: Some(name),
        hosts: group.hosts,
        listeners: group.listeners,
        certificate,
        limit: settings.limit,
        min_client_rate: None,
        max_body_mib: settings.max_body_mib,
        compress_backend: false,
        cache: false,
        log_query: true,
        headers: settings.headers,
        routes: routes.map(|(path, action)| action.route(path)).collect(),
    };
    ImportedSite {
        site,
        doubts,
        logs: Vec::new(),
    }
}
