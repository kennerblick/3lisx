//! `ProxyPass` and the backends that it names.

use elisx_config::check_server;

use super::{
    Context,
    known::UNKNOWN,
    section::{Kind, Reason, Section},
    server::Server,
};
use crate::{
    Level::Differs,
    directive::Directive,
    output::{upstream_for, with_port},
    route::is_same,
};

const ONLY_HTTP: &str = "only backends that speak HTTP are supported";

/// Settings of a backend that change nothing about who gets an answer.
const HARMLESS: &str = "acquire addressttl connectiontimeout disablereuse enablereuse \
                        flushpackets flushwait growth hcexpr hcfails hcinterval hcmethod \
                        hcpasses hctemplate hcuri iobuffersize keepalive lbmethod lbset \
                        loadfactor max min nocanon nofailover ping receivebuffersize \
                        redirect responsefieldsize retry route scolonpathdelim smax \
                        stickysession stickysessionsep timeout ttl upgrade";

/// A line of `ProxyPass`, also inside of `<Location>`.
pub struct Pass<'a> {
    pub line: &'a Directive,
    /// Empty if it is no fixed path.
    pub path: &'a str,
    pub target: &'a str,
    pub options: &'a [String],
}

/// The name of the upstream for a target such as `http://app:8080/path`.
pub fn upstream<'a>(
    context: &mut Context<'a>,
    server: &Server<'a>,
    pass: &Pass<'a>,
) -> Result<String, Reason<'a>> {
    let refuse = |message: &str| (pass.line, message.to_owned());
    check_options(pass.options).map_err(refuse)?;
    let (address, rest) = split(pass.target).map_err(refuse)?;
    let servers = servers(server, &address).map_err(|reason| {
        let (line, message) = reason;
        (line.unwrap_or(pass.line), message)
    })?;
    let rest = if rest.is_empty() { "/" } else { rest };
    if !is_same(pass.path, rest) {
        let message = "the backend would get another path than the visitor asked for";
        return Err(refuse(message));
    }
    let notes = &mut context.notes;
    if servers.iter().any(|server| server.starts_with("https://")) {
        let message = "the backend needs TLS 1.3 and a certificate that this system trusts";
        notes.add(Differs, pass.line, message);
    }
    let keeps_host = server.last("proxypreservehost");
    if !keeps_host.is_some_and(|line| line.argument(0).eq_ignore_ascii_case("on")) {
        let message = "the backend gets the host that the visitor asked for, not its own";
        notes.add(Differs, pass.line, message);
    }
    let name = address.split_once("://").map_or("", |(_, name)| name);
    Ok(upstream_for(&mut context.upstreams, name, servers, None))
}

/// The servers of a balancer, or the only one. Errors can have a line of their own.
fn servers<'a>(
    server: &Server<'a>,
    address: &str,
) -> Result<Vec<String>, (Option<&'a Directive>, String)> {
    let at = |(line, message)| (Some(line), message);
    let is_balancer = |section: &&Section| {
        let name = section.line.argument(0).to_lowercase();
        name.starts_with("balancer:")
    };
    let sections = server.sections.iter();
    let (balancers, others): (Vec<_>, Vec<_>) = sections
        .filter(|section| section.kind == Kind::Proxy)
        .partition(is_balancer);
    // Protection of one backend could also count for another name of it.
    if let Some(reason) = others.iter().find_map(|section| section.obstacle(true)) {
        return Err(at(reason));
    }
    if !address.starts_with("balancer://") {
        return Ok(vec![address.to_owned()]);
    }
    let is_this = |section: &&&Section| {
        split(section.line.argument(0)).is_ok_and(|(name, _)| name == address)
    };
    let mut found = balancers.iter().filter(is_this).peekable();
    if found.peek().is_none() {
        return Err((None, "there is no such balancer".into()));
    }
    let mut servers = Vec::new();
    for balancer in found {
        if let Some(reason) = balancer.obstacle(true) {
            return Err(at(reason));
        }
        servers.extend(members(balancer.line).map_err(at)?);
    }
    servers.sort();
    servers.dedup();
    match servers.is_empty() {
        true => Err((None, "the balancer has no servers".into())),
        false => Ok(servers),
    }
}

fn members(section: &Directive) -> Result<Vec<String>, Reason<'_>> {
    let members = section.named("balancermember").map(|line| {
        let refuse = |message: &str| (line, message.to_owned());
        let options = line.arguments.get(1..).unwrap_or_default();
        check_options(options).map_err(refuse)?;
        let (address, rest) = split(line.argument(0)).map_err(refuse)?;
        match rest.trim_matches('/').is_empty() {
            true => Ok(address),
            false => Err(refuse("only servers without a path are possible")),
        }
    });
    members.collect()
}

fn check_options(options: &[String]) -> Result<(), &'static str> {
    let is_harmless = |option: &String| {
        let name = option.split('=').next().unwrap_or_default().to_lowercase();
        HARMLESS.split_whitespace().any(|known| known == name)
    };
    match options.iter().all(is_harmless) {
        true => Ok(()),
        false => Err(UNKNOWN),
    }
}

/// Splits a target into an address, as 3lisx needs it, and the path.
fn split(target: &str) -> Result<(String, &str), &'static str> {
    if target.contains(['$', '%', '|', '{']) {
        return Err("only fixed addresses are possible");
    }
    let (scheme, rest) = target.split_once("://").ok_or(ONLY_HTTP)?;
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (scheme, port) = match scheme.to_lowercase().as_str() {
        "balancer" => return Ok((format!("balancer://{}", host.to_lowercase()), path)),
        "http" | "ws" => ("http", 80),
        "https" | "wss" => ("https", 443),
        _ => return Err(ONLY_HTTP),
    };
    let address = format!("{scheme}://{}", with_port(host, port));
    match check_server(&address) {
        Ok(()) => Ok((address, path)),
        Err(_) => Err("this is not the address of a server"),
    }
}
