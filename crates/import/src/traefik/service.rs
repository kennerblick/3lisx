use elisx_config::{Check, check_server};

use super::{
    Context, Refusal, known::refuse_unknown, middleware::seconds, router::Router, tree::Node,
};
use crate::{
    Level::Differs,
    note::Notes,
    output::{upstream_for, with_port},
};

const LONGEST_INTERVAL: f64 = 3600.0;

/// Without an entry, Traefik asks every 30 seconds.
const USUAL_INTERVAL: f64 = 30.0;

const UNKNOWN_PORT: &str =
    "only the image knows the port, so it needs the label loadbalancer.server.port";

/// The name of the upstream for a router.
pub fn convert<'a>(context: &mut Context<'a>, router: &Router<'a>) -> Result<String, Refusal<'a>> {
    let (place, name) = match router.node.get("service") {
        Some(service) => (service, service.text().unwrap_or_default()),
        None => match router.own_services[..] {
            [only] => (router.node, only),
            [] if router.provider == "docker" => return Err((router.node, UNKNOWN_PORT.into())),
            _ => return Err((router.node, "it does not name its service".into())),
        },
    };
    if name.ends_with("@internal") {
        return Err((place, "only Traefik has this service".into()));
    }
    let Some(found) = context.definitions.services.find_all(name, router.provider) else {
        return Err((place, format!("the files do not define {name:?}")));
    };
    let (service, containers) = (found.node, found.containers.clone());
    service.use_it();
    let unknown = "only a load balancer with fixed servers is possible";
    let Some(balancer) = service.get("loadBalancer") else {
        return Err((service, unknown.into()));
    };
    let translated = ["healthCheck", "passHostHeader", "server", "servers"];
    if let Some(node) =
        refuse_unknown(service, &["loadBalancer"]).or_else(|| refuse_unknown(balancer, &translated))
    {
        return Err((node, unknown.into()));
    }
    if balancer
        .get("passHostHeader")
        .is_some_and(|node| !node.is_on())
    {
        let message = "the backend gets the host that the visitor asked for, not its own";
        context.notes.add(Differs, balancer, message);
    }

    let mut servers = Vec::new();
    for node in balancer
        .get("servers")
        .map(Node::elements)
        .unwrap_or_default()
    {
        node.use_it();
        if let Some(unknown) = refuse_unknown(node, &["url"]) {
            return Err((unknown, "3lisx has nothing that corresponds to it".into()));
        }
        let url = node.get("url").and_then(Node::text).unwrap_or_default();
        servers.push(address(url).map_err(|message| (node, message))?);
    }
    if let Some(server) = balancer.get("server") {
        for container in containers {
            let url = address_of_container(server, container);
            servers.push(url.map_err(|message| (server, message))?);
        }
        let message = "3lisx only finds it by this name in the same network of Docker";
        context.notes.add(Differs, server, message);
    }
    if servers.is_empty() {
        return Err((balancer, "it has no servers".into()));
    }
    if servers.iter().any(|server| server.starts_with("https://")) {
        let message = "the backend needs TLS 1.3 and a certificate that this system trusts";
        context.notes.add(Differs, balancer, message);
    }
    servers.sort();
    servers.dedup();
    let check = balancer.get("healthCheck");
    let check = check.map(|node| check_of(&mut context.notes, node));
    let check = check.transpose()?;
    Ok(upstream_for(&mut context.upstreams, name, servers, check))
}

fn address_of_container(server: &Node, container: &str) -> Result<String, String> {
    if let Some(unknown) = refuse_unknown(server, &["port", "scheme", "url"]) {
        let name = unknown.path();
        return Err(format!("3lisx has nothing that corresponds to {name}"));
    }
    let text = |name| server.get(name).and_then(Node::text);
    if let Some(url) = text("url") {
        return address(url);
    }
    let port = text("port").ok_or(UNKNOWN_PORT)?;
    address(&format!(
        "{}://{container}:{port}",
        text("scheme").unwrap_or("http")
    ))
}

/// With a port and without a path, as 3lisx needs it.
fn address(url: &str) -> Result<String, String> {
    let (scheme, host) = url.split_once("://").unwrap_or_default();
    let usual_port = match scheme {
        "http" => 80,
        "https" => 443,
        _ => return Err("only http:// and https:// are possible".into()),
    };
    let host = host.strip_suffix('/').unwrap_or(host);
    let address = format!("{scheme}://{}", with_port(host, usual_port));
    check_server(&address)?;
    Ok(address)
}

fn check_of<'a>(notes: &mut Notes, node: &'a Node) -> Result<Check, Refusal<'a>> {
    if let Some(unknown) = refuse_unknown(node, &["interval", "path", "status"]) {
        return Err((unknown, "3lisx has nothing that corresponds to it".into()));
    }
    let text = |name| node.get(name).and_then(Node::text);
    let interval = text("interval").map_or(Some(USUAL_INTERVAL), seconds);
    let Some(interval) = interval else {
        return Err((node, "this is not a duration".into()));
    };
    let status = text("status").and_then(|status| status.parse().ok());
    if status.is_none() {
        let message = "only a server that answers with status 200 counts as healthy";
        notes.add(Differs, node, message);
    }
    Ok(Check {
        path: text("path").unwrap_or("/").into(),
        status: status.unwrap_or(200),
        interval_seconds: interval.ceil().clamp(1.0, LONGEST_INTERVAL) as u64,
    })
}
