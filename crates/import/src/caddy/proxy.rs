use elisx_config::{Check, Upstream, check_server};

use super::{Refusal, headers, known, matcher};
use crate::{
    Level::Differs,
    arrange::Settings,
    directive::Directive,
    note::Notes,
    output::{upstream_for, with_port},
    route::backend_header,
    units::seconds,
};

pub const ONLY_HTTP: &str = "only backends that speak HTTP are supported";

/// Without an entry, Caddy asks every 30 seconds.
const USUAL_INTERVAL: f64 = 30.0;

const LONGEST_INTERVAL: f64 = 3600.0;

/// What `reverse_proxy` says about its backend.
#[derive(Default)]
struct Proxy<'a> {
    servers: Vec<&'a str>,
    needs_https: bool,
    check_path: Option<&'a str>,
    check_status: Option<u16>,
    check_interval: Option<f64>,
}

/// The name of the upstream for `reverse_proxy`.
pub fn convert<'a>(
    notes: &mut Notes,
    upstreams: &mut Vec<Upstream>,
    line: &'a Directive,
    arguments: &'a [String],
    settings: &mut Settings,
) -> Result<String, Refusal<'a>> {
    let mut proxy = Proxy {
        servers: arguments.iter().map(String::as_str).collect(),
        ..Proxy::default()
    };
    for inner in line.children() {
        proxy.apply(notes, inner, settings)?;
    }
    let servers = proxy.servers.iter();
    let servers = servers.map(|text| address(text, proxy.needs_https));
    let servers: Result<Vec<String>, String> = servers.collect();
    let mut servers = servers.map_err(|message| (line, message))?;
    servers.sort();
    servers.dedup();
    let Some((scheme, name)) = servers.first().and_then(|first| first.split_once("://")) else {
        return Err((line, "it has no fixed servers".into()));
    };
    if scheme == "https" {
        let message = "the backend needs TLS 1.3 and a certificate that this system trusts, and \
                       it gets the host that the visitor asked for, not its own";
        notes.add(Differs, line, message);
    }
    if settings.max_body_mib.is_none() {
        let message = "requests with more than 100 MiB are refused, unless the site gets \
                       max_body_mib";
        notes.add(Differs, line, message);
    }
    let name = name.to_owned();
    Ok(upstream_for(upstreams, &name, servers, proxy.check()))
}

impl<'a> Proxy<'a> {
    fn apply(
        &mut self,
        notes: &mut Notes,
        line: &'a Directive,
        settings: &mut Settings,
    ) -> Result<(), Refusal<'a>> {
        let value = line.argument(0);
        match line.name.as_str() {
            "to" => {
                let servers = line.arguments.iter().map(String::as_str);
                self.servers.extend(servers);
            }
            "health_uri" => self.check_path = Some(value),
            "health_interval" => {
                let message = || (line, "this is not a duration".into());
                self.check_interval = Some(seconds(value).ok_or_else(message)?);
            }
            "health_status" => {
                self.check_status = value.parse().ok();
                if self.check_status.is_none() {
                    let message = "only a server that answers with status 200 counts as healthy";
                    notes.add(Differs, line, message);
                }
            }
            "header_up" => {
                let message = header_for_backend(line).map_err(|e| (line, e.into()))?;
                if let Some(message) = message {
                    notes.add(Differs, line, message);
                }
            }
            "header_down" => headers::change(notes, line, &line.arguments, settings),
            "transport" if value == "http" => {
                for inner in line.children() {
                    self.needs_https |= inner.name.starts_with("tls");
                    explain(notes, "transport", inner)?;
                }
            }
            "transport" => return Err((line, ONLY_HTTP.into())),
            "method" | "rewrite" => {
                let message = "3lisx always uses the original path and method";
                return Err((line, message.into()));
            }
            _ => explain(notes, "reverse_proxy", line)?,
        }
        Ok(())
    }

    fn check(&self) -> Option<Check> {
        let interval = self.check_interval.unwrap_or(USUAL_INTERVAL);
        Some(Check {
            path: self.check_path?.into(),
            status: self.check_status.unwrap_or(200),
            interval_seconds: interval.ceil().clamp(1.0, LONGEST_INTERVAL) as u64,
        })
    }
}

fn explain<'a>(notes: &mut Notes, around: &str, line: &'a Directive) -> Result<(), Refusal<'a>> {
    let found = known::find(around, &line.name);
    let (level, message) = found.map_err(|message| (line, message.into()))?;
    notes.add(level, line, message);
    Ok(())
}

/// What to say about `header_up` or `request_header`, or why it is not possible.
pub fn header_for_backend(line: &Directive) -> Result<Option<&'static str>, &'static str> {
    let (_, words) = matcher::split(&line.arguments);
    let (name, values) = words.split_first().ok_or(known::UNKNOWN)?;
    if !name.eq_ignore_ascii_case("host") {
        return backend_header(name).map(Some);
    }
    let is_requested_host = |value: &String| {
        let name = value.trim_start_matches('{').trim_end_matches('}');
        ["host", "hostport"].contains(&name.trim_start_matches("http.request."))
    };
    let message = "the backend gets the host that the visitor asked for";
    Ok((!values.iter().all(is_requested_host)).then_some(message))
}

/// With a scheme and a port, as 3lisx needs it.
pub fn address(text: &str, needs_https: bool) -> Result<String, String> {
    if text.contains(['{', '}']) {
        return Err("placeholders are not possible".into());
    }
    let (scheme, host) = text.split_once("://").unwrap_or(("http", text));
    let (scheme, usual_port) = match scheme {
        _ if text.starts_with("unix/") || text.starts_with("unix+") => {
            return Err("sockets in the file system are not supported".into());
        }
        "https" => ("https", 443),
        "http" if needs_https => ("https", 443),
        "http" => ("http", 80),
        _ => return Err(ONLY_HTTP.into()),
    };
    let host = match host.starts_with(':') {
        true => format!("localhost{host}"),
        false => host.to_owned(),
    };
    let address = format!("{scheme}://{}", with_port(&host, usual_port));
    check_server(&address)?;
    Ok(address)
}
