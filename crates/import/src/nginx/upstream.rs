use std::collections::BTreeMap;

use elisx_config::{Upstream, check_server};

use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    directive::Directive,
    note::Notes,
    output::{upstream_for, with_port},
};

const ONLY_FASTCGI: &str = "sockets in the file system are only possible for FastCGI";

#[derive(Default)]
pub struct Upstreams {
    /// By name.
    groups: BTreeMap<String, Group>,
    used: Vec<Upstream>,
}

/// An `upstream` block.
struct Group {
    setting: Directive,
    /// Without a scheme, because only `proxy_pass` and `fastcgi_pass` know it.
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
            return Err(ONLY_FASTCGI.into());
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
        self.find_group(scheme, host, usual_port)
    }

    /// The name of the upstream for `fastcgi_pass`.
    pub fn find_fastcgi(&mut self, address: &str) -> Result<String, String> {
        if address.contains('$') {
            return Err("variables are not possible".into());
        }
        self.find_group("fastcgi", address, 80)
    }

    /// `host` is the name of a group or the address of a single server.
    fn find_group(&mut self, scheme: &str, host: &str, port: u16) -> Result<String, String> {
        let servers = match self.groups.get_mut(host) {
            Some(group) => {
                group.is_used = true;
                group.servers.clone()
            }
            None if host.starts_with("unix:") => vec![host.into()],
            None => vec![with_port(host, port)],
        };
        let servers = servers.iter().map(|server| address(scheme, server));
        let servers = servers.collect::<Result<Vec<_>, _>>()?;
        if servers.is_empty() {
            return Err("none of its servers can be used".into());
        }
        for server in &servers {
            check_server(server)?;
        }
        // "php8.4-fpm" for "unix:/run/php/php8.4-fpm.sock"
        let name = host.rsplit('/').next().unwrap_or(host);
        let name = name.strip_suffix(".sock").unwrap_or(name);
        Ok(upstream_for(&mut self.used, name, servers, None))
    }

    pub fn into_parts(self, notes: &mut Notes) -> Vec<Upstream> {
        for group in self.groups.values().filter(|group| !group.is_used) {
            let message = "nothing that 3lisx can serve uses it";
            notes.add(NotNeeded, &group.setting, message);
        }
        self.used
    }
}

fn address(scheme: &str, server: &str) -> Result<String, &'static str> {
    match server.strip_prefix("unix:") {
        None => Ok(format!("{scheme}://{server}")),
        Some(path) if scheme == "fastcgi" => Ok(format!("fastcgi://{path}")),
        Some(_) => Err(ONLY_FASTCGI),
    }
}

/// The address of a server, unless it cannot be used.
fn server(notes: &mut Notes, setting: &Directive) -> Option<String> {
    let address = setting.argument(0);
    let problem = if setting.has("down") {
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
    match address.starts_with("unix:") {
        true => Some(address.into()),
        false => Some(with_port(address, 80)),
    }
}
