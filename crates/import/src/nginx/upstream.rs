use std::collections::BTreeMap;

use elisx_config::{Upstream, check_server};

use super::{Notes, parser::Directive};
use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    output::new_name,
};

#[derive(Default)]
pub struct Upstreams {
    /// By name.
    groups: BTreeMap<String, Group>,
    used: Vec<Upstream>,
}

/// An `upstream` block.
struct Group {
    setting: Directive,
    /// Without a scheme, because only `proxy_pass` names it.
    servers: Vec<String>,
    is_used: bool,
}

impl Upstreams {
    pub fn define(&mut self, notes: &mut Notes, setting: &Directive) {
        let mut servers = Vec::new();
        for inner in setting.children() {
            match inner.name.as_str() {
                "server" => servers.extend(server(notes, inner)),
                "keepalive" | "keepalive_requests" | "keepalive_time" | "keepalive_timeout"
                | "zone" | "resolver" | "resolver_timeout" => {
                    notes.add(NotNeeded, inner, "3lisx decides this itself");
                }
                "hash" | "ip_hash" | "sticky" => {
                    let message = "servers are used in turn, so a visitor does not stay with one";
                    notes.add(Differs, inner, message);
                }
                _ => notes.add(Differs, inner, "servers are used in turn"),
            }
        }
        // 3lisx refuses the same server twice, and weights are not possible anyway.
        let mut seen = std::collections::HashSet::new();
        servers.retain(|server: &String| seen.insert(server.clone()));
        let group = Group {
            setting: setting.clone(),
            servers,
            is_used: false,
        };
        self.groups.insert(setting.argument(0).into(), group);
    }

    /// The name of the upstream for `proxy_pass` in a location with this path.
    pub fn find(&mut self, url: &str, path: Option<&str>) -> Result<String, String> {
        if url.contains('$') {
            return Err("variables are not possible".into());
        }
        let (scheme, rest) = url.split_once("://").unwrap_or_default();
        let usual_port = match scheme {
            "http" => 80,
            "https" => 443,
            _ => return Err("only http:// and https:// are possible".into()),
        };
        if rest.starts_with("unix:") {
            return Err("sockets in the file system are not supported".into());
        }
        let (host, replacement) = match rest.find('/') {
            Some(slash) => (&rest[..slash], Some(&rest[slash..])),
            None => (rest, None),
        };
        if replacement.is_some() && replacement != path {
            let message = "the path in the address replaces the one of the location, but 3lisx \
                           always forwards the original path";
            return Err(message.into());
        }
        let servers: Vec<String> = match self.groups.get_mut(host) {
            Some(group) => {
                group.is_used = true;
                let servers = group.servers.iter();
                servers.map(|s| format!("{scheme}://{s}")).collect()
            }
            None => vec![format!("{scheme}://{}", with_port(host, usual_port))],
        };
        if servers.is_empty() {
            return Err("none of its servers can be used".into());
        }
        for server in &servers {
            check_server(server)?;
        }
        if let Some(known) = self.used.iter().find(|u| u.servers == servers) {
            return Ok(known.name.clone());
        }
        let name = new_name(host, self.used.iter().map(|u| u.name.as_str()));
        self.used.push(Upstream {
            name: name.clone(),
            servers,
            check: None,
        });
        Ok(name)
    }

    pub fn into_parts(self, notes: &mut Notes) -> Vec<Upstream> {
        for group in self.groups.values().filter(|group| !group.is_used) {
            let message = "nothing that 3lisx can serve uses it";
            notes.add(NotNeeded, &group.setting, message);
        }
        self.used
    }
}

/// The address of a server, unless it cannot be used.
fn server(notes: &mut Notes, setting: &Directive) -> Option<String> {
    let address = setting.argument(0);
    let problem = if address.starts_with("unix:") {
        Some("sockets in the file system are not supported")
    } else if setting.has("down") {
        Some("it is switched off")
    } else if setting.has("backup") {
        Some("3lisx has no servers for emergencies only, it would use this one all the time")
    } else {
        None
    };
    if let Some(problem) = problem {
        notes.add(LeftOut, setting, problem);
        return None;
    }
    if setting.arguments.len() > 1 {
        let message = "all servers get the same share, and a failed one is skipped for 10 seconds";
        notes.add(Differs, setting, message);
    }
    Some(with_port(address, 80))
}

fn with_port(host: &str, port: u16) -> String {
    let has_port = host
        .rsplit_once(':')
        .is_some_and(|(_, port)| port.parse::<u16>().is_ok());
    if has_port {
        host.into()
    } else {
        format!("{host}:{port}")
    }
}
