use std::net::{Ipv4Addr, SocketAddr};

use elisx_config::{Listener, Protocol};

use super::{known::refuse_unknown, tree::Node};
use crate::{
    Level::{Differs, LeftOut},
    note::Notes,
    output::new_listener,
    route::ALWAYS_TEMPORARY,
};

/// Traefik only uses it for its own pages.
const INTERNAL: &str = "traefik";

/// A port of Traefik that becomes a listener.
pub struct EntryPoint<'a> {
    pub name: &'a str,
    pub listener: Listener,
    /// Those of all its routers, before their own ones.
    pub middlewares: Option<&'a Node>,
    /// For routers without their own settings for TLS.
    pub tls: Option<&'a Node>,
    /// Where it sends everybody.
    pub redirect: Option<(&'a Node, String)>,
    /// For routers that do not name an entry point.
    pub is_default: bool,
}

impl EntryPoint<'_> {
    pub fn is_https(&self) -> bool {
        self.listener.protocol == Protocol::Https
    }
}

/// `uses_tls` tells whether a router with HTTPS names the entry point, or could do so
/// without a name if it is a usual one.
pub fn collect<'a>(
    notes: &mut Notes,
    nodes: &[(&'a str, &'a Node)],
    uses_tls: impl Fn(&str, bool) -> bool,
) -> Vec<EntryPoint<'a>> {
    let has_chosen = nodes.iter().any(|(_, node)| is_chosen(node));
    let mut result: Vec<EntryPoint> = Vec::new();
    for (name, node) in nodes {
        node.use_it();
        let address = match address(node) {
            Ok(address) => address,
            Err(message) => {
                notes.add(LeftOut, *node, message);
                continue;
            }
        };
        let http = node.get("http");
        let redirect = http.and_then(|http| http.find(&["redirections", "entryPoint"]));
        let redirect = match redirect.map(|redirect| (redirect, target(notes, redirect, nodes))) {
            Some((redirect, Some(target))) => Some((redirect, target)),
            Some((_, None)) => continue,
            None => None,
        };
        let is_default = match has_chosen {
            true => is_chosen(node),
            false => *name != INTERNAL,
        };
        let tls = http.and_then(|http| http.get("tls")).filter(|t| t.is_on());
        let only_http = redirect.is_some() || address.port() == 80;
        let https = tls.is_some() || (!only_http && uses_tls(name, is_default));
        let used = result.iter().map(|entry| entry.listener.name.as_str());
        let listener = new_listener(address, https, used);
        explain(notes, node, &listener);
        result.push(EntryPoint {
            name,
            listener,
            middlewares: http.and_then(|http| http.get("middlewares")),
            tls,
            redirect,
            is_default,
        });
    }
    result
}

fn is_chosen(node: &Node) -> bool {
    node.get("asDefault").is_some_and(Node::is_true)
}

fn address(node: &Node) -> Result<SocketAddr, &'static str> {
    if node.get("proxyProtocol").is_some() {
        return Err("the PROXY protocol is not supported");
    }
    let text = node.get("address").and_then(Node::text).unwrap_or_default();
    let (text, protocol) = text.split_once('/').unwrap_or((text, "tcp"));
    if protocol != "tcp" {
        return Err("only TCP is supported");
    }
    let http = node.get("http");
    let known = ["redirections", "middlewares", "tls"];
    let unknown = refuse_unknown(node, &["address", "asDefault", "http"])
        .or_else(|| refuse_unknown(http?, &known));
    if unknown.is_some() {
        return Err("it has a setting that 3lisx does not know");
    }
    let with_host = match text.starts_with(':') {
        true => format!("{}{text}", Ipv4Addr::UNSPECIFIED),
        false => text.to_owned(),
    };
    let address = with_host.parse::<SocketAddr>().ok();
    let address = address.filter(|address| address.port() > 0);
    address.ok_or("only a port with or without an IP address is possible")
}

/// The complete address for `to: websecure` or `to: ":443"`.
fn target(notes: &mut Notes, redirect: &Node, entries: &[(&str, &Node)]) -> Option<String> {
    let to = redirect.get("to").and_then(Node::text).unwrap_or_default();
    let mut entries = entries.iter().filter(|(name, _)| *name == to);
    let address = match entries.next() {
        Some((_, entry)) => entry.get("address").and_then(Node::text)?,
        None => to,
    };
    let port = address.rsplit_once(':').map(|(_, port)| port);
    let port = port.and_then(|port| port.trim_end_matches("/tcp").parse::<u16>().ok());
    let scheme = redirect.get("scheme").and_then(Node::text);
    let scheme = scheme.unwrap_or("https");
    let Some(port) = port.filter(|_| ["http", "https"].contains(&scheme)) else {
        notes.add(LeftOut, redirect, "its target is not known");
        return None;
    };
    notes.add(Differs, redirect, ALWAYS_TEMPORARY);
    Some(redirect_to(scheme, port))
}

pub fn redirect_to(scheme: &str, port: u16) -> String {
    match (scheme, port) {
        ("http", 80) | ("https", 443) => format!("{scheme}://{{host}}{{uri}}"),
        _ => format!("{scheme}://{{host}}:{port}{{uri}}"),
    }
}

fn explain(notes: &mut Notes, node: &Node, listener: &Listener) {
    let message = "requests with more than 100 MiB are refused, unless the site gets max_body_mib";
    notes.add(Differs, node, message);
    if listener.address.ip().is_unspecified() && listener.address.is_ipv4() {
        let message = "only for IPv4, IPv6 needs its own listener";
        notes.add(Differs, node, message);
    }
    if listener.protocol == Protocol::Https {
        let message = "only TLS 1.3 is possible, unless the listener gets tls_profile = \
                       \"compatibility\"";
        notes.add(Differs, node, message);
    }
}
