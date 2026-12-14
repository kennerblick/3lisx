//! The servers of a backend, and how they are checked.

use elisx_config::{Check, check_server};

use super::{
    Context, Refusal,
    known::{UNKNOWN, explain, parameters},
    proxy::{Proxy, Rule},
};
use crate::{Level::Differs, note::Notes, output::upstream_for, units::seconds};

const LONGEST_INTERVAL: f64 = 3600.0;

/// HAProxy checks servers this often unless something else is written.
const USUAL_INTERVAL: f64 = 2.0;

#[derive(Clone, Default)]
struct Server {
    is_https: bool,
    is_checked: bool,
    is_left_out: bool,
    interval: Option<f64>,
}

/// The name of the upstream with the servers of a backend.
pub fn upstream<'a>(context: &mut Context<'a>, proxy: &Proxy<'a>) -> Result<String, Refusal<'a>> {
    let mut usual = Server::default();
    let mut addresses = Vec::new();
    let mut checked: Option<Server> = None;
    for rule in &proxy.rules {
        let refuse = |message: &str| (rule.line, message.to_owned());
        let words = match rule.line.name.as_str() {
            "default-server" => rule.words,
            "server" => rule.words.get(2..).unwrap_or_default(),
            "server-template" | "dispatch" => {
                return Err(refuse("only servers with a fixed address are possible"));
            }
            _ => continue,
        };
        let mut server = usual.clone();
        server
            .read(&mut context.notes, rule, words)
            .map_err(refuse)?;
        if rule.line.name == "default-server" {
            usual = server;
            continue;
        }
        let address = address(rule.word(1), server.is_https).map_err(refuse)?;
        if server.is_left_out {
            let message = "only servers that always get requests are possible, so this one is \
                           missing";
            context.notes.add(Differs, rule.line, message);
            continue;
        }
        if server.is_https {
            let message = "the backend needs TLS 1.3 and a certificate that this system trusts";
            context.notes.add(Differs, rule.line, message);
        }
        if server.is_checked {
            checked.get_or_insert(server);
        }
        addresses.push(address);
    }
    if addresses.is_empty() {
        let message = "there is no server that always gets requests".to_owned();
        return Err((proxy.section, message));
    }
    addresses.sort();
    addresses.dedup();
    let check = checked.and_then(|server| check(&mut context.notes, proxy, &server));
    let name = proxy.name();
    Ok(upstream_for(&mut context.upstreams, name, addresses, check))
}

impl Server {
    fn read(
        &mut self,
        notes: &mut Notes,
        rule: &Rule,
        words: &[String],
    ) -> Result<(), &'static str> {
        for (name, value) in parameters(words) {
            match name {
                "ssl" => self.is_https = true,
                "check" => self.is_checked = true,
                "backup" | "disabled" => self.is_left_out = true,
                "no-backup" | "enabled" => self.is_left_out = false,
                "no-ssl" => self.is_https = false,
                "no-check" => self.is_checked = false,
                "inter" => self.interval = time(value),
                "downinter" | "fastinter" => {}
                "crt" => return Err("3lisx cannot show a certificate to a backend"),
                "proto" if value != "h1" => {
                    return Err("3lisx chooses the protocol for backends itself");
                }
                "proto" => {}
                "weight" if value == "0" => self.is_left_out = true,
                _ if name.starts_with("send-proxy") => {
                    return Err("3lisx does not send the PROXY protocol");
                }
                _ => explain(notes, rule.line, "server", name)?,
            }
        }
        Ok(())
    }
}

/// `app:8080` as 3lisx writes it.
fn address(text: &str, is_https: bool) -> Result<String, &'static str> {
    const MESSAGE: &str = "only servers with a name or an address and a port are possible";
    let text = match text.split_once('@') {
        Some(("ipv4" | "ipv6" | "tcp" | "tcp4" | "tcp6", text)) => text,
        Some(_) => return Err(MESSAGE),
        None => text,
    };
    let (host, port) = text.rsplit_once(':').ok_or(MESSAGE)?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let is_number = !port.is_empty() && port.bytes().all(|c| c.is_ascii_digit());
    if !is_number || host.is_empty() || host.contains(['/', '$']) || host == "*" {
        return Err(MESSAGE);
    }
    let scheme = if is_https { "https" } else { "http" };
    let address = match host.contains(':') {
        true => format!("{scheme}://[{host}]:{port}"),
        false => format!("{scheme}://{host}:{port}"),
    };
    check_server(&address).map_err(|_| MESSAGE)?;
    Ok(address)
}

/// Without a unit, a number means milliseconds.
fn time(text: &str) -> Option<f64> {
    match text.parse::<u32>() {
        Ok(number) => Some(f64::from(number) / 1000.0),
        Err(_) => seconds(text),
    }
}

/// `None` if the servers are not checked with HTTP.
fn check(notes: &mut Notes, proxy: &Proxy, server: &Server) -> Option<Check> {
    let Some(option) = proxy.option("httpchk") else {
        let message = "3lisx only checks servers with HTTP, see [upstream.check]";
        notes.add(Differs, proxy.section, message);
        return None;
    };
    let mut path = match option.words {
        [_] => "/",
        [_, path] => path,
        [_, _, path, ..] => path,
        [] => return None,
    };
    let mut status = None;
    for rule in proxy.named("http-check") {
        let words: Vec<&str> = rule.words.iter().map(String::as_str).collect();
        match words[..] {
            ["send", ..] => {
                let uri = words.iter().position(|word| *word == "uri");
                path = uri.map_or(path, |uri| rule.word(uri + 1));
            }
            ["expect", .., "status", number] => status = number.parse().ok(),
            _ => {}
        }
    }
    if !path.starts_with('/') || path.contains(char::is_whitespace) {
        notes.add(Differs, option.line, UNKNOWN);
        return None;
    }
    let status = status.unwrap_or(200);
    let message = format!(
        "3lisx asks with GET and without other headers, and only status {status} counts as healthy"
    );
    notes.add(Differs, option.line, message);
    let interval = server.interval.unwrap_or(USUAL_INTERVAL);
    Some(Check {
        path: path.into(),
        status,
        interval_seconds: interval.ceil().clamp(1.0, LONGEST_INTERVAL) as u64,
    })
}
