use elisx_config::{Listener, Protocol, Site, check_host, check_start_page};

use super::{
    Context,
    redirect::{Origin, Reply},
    routes::{self, all_locations},
    scope::{Place, Scope},
};
use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    directive::Directive,
    output::{ImportedSite, new_name},
    route::{ALWAYS_TEMPORARY, Action},
};

/// Settings that belong to this module and `routes`, all others to `scope`.
const OWN: [&str; 8] = [
    "if",
    "listen",
    "location",
    "return",
    "rewrite",
    "server_name",
    "ssl",
    "try_files",
];

/// `None` if nothing of the server can be used.
pub fn convert(context: &mut Context, server: &Directive, outer: &Scope) -> Option<ImportedSite> {
    let listeners = context.listeners.of_server(&mut context.notes, server);
    if listeners.is_empty() {
        let message = "it has no address that 3lisx can use";
        context.notes.add(LeftOut, server, message);
        return None;
    }
    let hosts = hosts(context, server, &listeners);
    if hosts.is_empty() {
        let message = "a site needs host names, requests for all others get status 421";
        context.notes.add(LeftOut, server, message);
        return None;
    }

    context.server = Some(server.clone());
    let settings = server.children().iter();
    let settings = settings.filter(|s| !OWN.contains(&s.name.as_str()));
    let mut scope = outer.enter(context, settings, Place::Server);
    let origin = origin(&listeners, &hosts);
    let routes = match answer_to_all(context, server, &mut scope, &hosts, &origin) {
        Some(Reply::Status) => {
            let message = "a fixed answer is not possible, requests get status 421 instead";
            context.notes.add(LeftOut, server, message);
            return None;
        }
        // NGINX redirects before it looks at passwords or addresses.
        Some(Reply::Redirect(target)) => {
            for location in all_locations(server) {
                let message = "NGINX never gets there, because the redirect comes first";
                context.notes.add(NotNeeded, location, message);
            }
            vec![Action::Redirect(target).route("/".into())]
        }
        None => routes::convert(context, server, &mut scope, &origin),
    };
    if routes.is_empty() {
        let message = "none of its locations can be used";
        context.notes.add(LeftOut, server, message);
        return None;
    }

    let is_unencrypted = listeners.iter().any(|l| l.protocol == Protocol::Http);
    if is_unencrypted && routes.iter().any(|route| route.login.is_some()) {
        let message = "a login needs HTTPS only, otherwise others can read its cookie";
        scope.doubt(context, server, message);
    }

    let name = new_name(&hosts[0], context.site_names.iter().map(String::as_str));
    context.site_names.push(name.clone());
    let has_backend = routes.iter().any(|route| route.upstream.is_some());
    let mut site = Site {
        login: None,
        name: Some(name),
        certificate: certificate(context, server, &listeners, &hosts, &mut scope),
        limit: scope.limit.clone(),
        min_client_rate: None,
        max_body_mib: scope.max_body_mib.filter(|_| has_backend),
        compress_backend: false,
        cache: false,
        log_query: true,
        headers: scope.headers(),
        listeners: listeners.into_iter().map(|l| l.name).collect(),
        hosts,
        routes,
    };
    remove_start_pages(context, server, &mut site);
    let logs = scope.access_logs.into_iter().flatten();
    Some(ImportedSite {
        site,
        logs: logs.chain(scope.error_logs).collect(),
        doubts: scope.doubts,
    })
}

/// Only those stay that 3lisx can deliver or run.
fn remove_start_pages(context: &mut Context, server: &Directive, site: &mut Site) {
    for number in 0..site.routes.len() {
        let route = &site.routes[number];
        let Some(mut index) = route.index.clone() else {
            continue;
        };
        index.retain(|name| {
            let result = check_start_page(site, route, name);
            if let Err(message) = &result {
                let message = format!("index of {:?}: {message}", route.title());
                context.notes.add(Differs, server, message);
            }
            result.is_ok()
        });
        let is_usual = index.is_empty() || index == ["index.html"];
        site.routes[number].index = (!is_usual).then_some(index);
    }
}

/// The names that 3lisx can serve and that no earlier server has.
fn hosts(context: &mut Context, server: &Directive, listeners: &[Listener]) -> Vec<String> {
    let mut hosts: Vec<String> = Vec::new();
    for setting in server.named("server_name") {
        let names = setting
            .arguments
            .iter()
            .map(|name| name.to_ascii_lowercase());
        let names = names.flat_map(|name| match name.strip_prefix('.') {
            Some(parent) => vec![parent.to_owned(), format!("*.{parent}")],
            None => vec![name],
        });
        // "_" is the usual way to say "everything else".
        for name in names.filter(|name| !name.is_empty() && name != "_") {
            if hosts.contains(&name) {
                continue;
            }
            if let Err(message) = check_host(&name) {
                context.notes.add(LeftOut, setting, message);
                continue;
            }
            let places = || listeners.iter().map(|l| (l.name.clone(), name.clone()));
            if places().any(|place| context.hosts.contains(&place)) {
                let message = format!("{name:?} already belongs to another site");
                context.notes.add(LeftOut, setting, message);
                continue;
            }
            if name.starts_with("*.") {
                let message = "a wildcard stands for one part of a name, not for several";
                context.notes.add(Differs, setting, message);
            }
            context.hosts.extend(places());
            hosts.push(name);
        }
    }
    hosts
}

fn origin(listeners: &[Listener], hosts: &[String]) -> Origin {
    let is_https = |l: &&Listener| l.protocol == Protocol::Https;
    let usual_port = |l: &Listener| if is_https(&l) { 443 } else { 80 };
    Origin {
        scheme: match listeners.iter().filter(is_https).count() {
            0 => Some("http"),
            https if https == listeners.len() => Some("https"),
            _ => None,
        },
        uses_usual_ports: listeners.iter().all(|l| l.address.port() == usual_port(l)),
        first_host: hosts[0].clone(),
    }
}

/// The certificate of a site with HTTPS. Without one, the site cannot become active.
fn certificate(
    context: &mut Context,
    server: &Directive,
    listeners: &[Listener],
    hosts: &[String],
    scope: &mut Scope,
) -> Option<String> {
    if listeners.iter().all(|l| l.protocol == Protocol::Http) {
        return None;
    }
    if let (Some(chain), Some(key)) = (&scope.chain, &scope.key) {
        return Some(context.certificate(&hosts[0], chain, key));
    }
    let message = "HTTPS needs the files of a certificate and its key";
    scope.doubt(context, server, message);
    None
}

/// The answer of a server that does not look at its locations.
fn answer_to_all(
    context: &mut Context,
    server: &Directive,
    scope: &mut Scope,
    hosts: &[String],
    origin: &Origin,
) -> Option<Reply> {
    if let Some(target) = redirect_by_certbot(server, hosts, origin) {
        context.notes.add(Differs, server, ALWAYS_TEMPORARY);
        return Some(Reply::Redirect(target));
    }
    for setting in server.children() {
        let reply = match setting.name.as_str() {
            "return" => origin.reply(setting),
            "rewrite" => origin.rewrite(setting),
            "if" => Err("conditions are not supported"),
            _ => continue,
        };
        match reply {
            Ok(reply) => {
                if let Reply::Redirect(_) = reply {
                    context.notes.add(Differs, setting, ALWAYS_TEMPORARY);
                }
                return Some(reply);
            }
            Err(message) => scope.doubt(context, setting, message),
        }
    }
    None
}

/// Certbot writes a condition with the same redirect for each host:
/// `if ($host = example.com) { return 301 https://$host$request_uri; }`
fn redirect_by_certbot(server: &Directive, hosts: &[String], origin: &Origin) -> Option<String> {
    let mut redirects = Vec::new();
    for setting in server.children() {
        match setting.name.as_str() {
            "if" => redirects.push(redirect_of_host(setting, origin)?),
            "return" => break,
            "rewrite" => return None,
            _ => {}
        }
    }
    let (_, first) = redirects.first()?;
    let covers = |host: &String| redirects.iter().any(|(known, _)| known == host);
    let is_same = redirects.iter().all(|(_, target)| target == first);
    (is_same && hosts.iter().all(covers)).then(|| first.clone())
}

fn redirect_of_host(setting: &Directive, origin: &Origin) -> Option<(String, String)> {
    let condition = setting.arguments.join(" ");
    let host = condition.strip_prefix("($host = ")?.strip_suffix(')')?;
    let [answer] = setting.children() else {
        return None;
    };
    match origin.reply(answer) {
        Ok(Reply::Redirect(target)) if answer.name == "return" => {
            Some((host.trim().to_ascii_lowercase(), target))
        }
        _ => None,
    }
}
