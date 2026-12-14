use std::collections::BTreeMap;

use elisx_config::RequestLimit;

use super::{Context, Refusal, entry::redirect_to, known::refuse_unknown, regex, tree::Node};
use crate::{
    Level::{Differs, NotNeeded},
    route::{ALWAYS_TEMPORARY, is_only_from_backends},
};

const DEEPEST_CHAIN: usize = 16;

/// What 3lisx can only do for a whole site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub headers: BTreeMap<String, String>,
    pub limit: Option<RequestLimit>,
    pub max_body_mib: Option<u32>,
}

/// Where a request arrives.
pub struct Visit<'a> {
    pub is_https: bool,
    pub port: u16,
    pub host: &'a str,
}

/// Goes through middlewares in the order in which Traefik uses them. Returns the target if
/// one of them redirects.
pub fn apply<'a>(
    context: &mut Context<'a>,
    list: &'a Node,
    provider: &str,
    visit: &Visit,
    settings: &mut Settings,
) -> Result<Option<String>, Refusal<'a>> {
    apply_list(context, list, provider, visit, settings, 0)
}

fn apply_list<'a>(
    context: &mut Context<'a>,
    list: &'a Node,
    provider: &str,
    visit: &Visit,
    settings: &mut Settings,
    depth: usize,
) -> Result<Option<String>, Refusal<'a>> {
    if depth > DEEPEST_CHAIN {
        return Err((list, "too many middlewares inside each other".into()));
    }
    for name in list.texts() {
        let definition = context.definitions.middlewares.find(name, provider);
        let Some((definition, provider)) = definition else {
            return Err((list, format!("the files do not define {name:?}")));
        };
        definition.use_it();
        let [(kind, node)] = definition.entries() else {
            return Err((definition, "this is not a middleware".into()));
        };
        node.use_it();
        let kind = kind.to_ascii_lowercase();
        if let Some(inner) = node.get("middlewares").filter(|_| kind == "chain") {
            if let Some(target) = apply_list(context, inner, provider, visit, settings, depth + 1)?
            {
                return Ok(Some(target));
            }
            continue;
        }
        let translated: &[&str] = match kind.as_str() {
            "buffering" => &["maxRequestBodyBytes"],
            "headers" => HEADERS,
            "ratelimit" => &["average", "burst", "period"],
            "redirectregex" => &["regex", "replacement"],
            "redirectscheme" => &["port", "scheme"],
            _ => &[],
        };
        let is_translated = !translated.is_empty();
        if let Some(unknown) = refuse_unknown(node, translated).filter(|_| is_translated) {
            return Err((unknown, "3lisx has nothing that corresponds to it".into()));
        }
        match kind.as_str() {
            "buffering" => limit_body(context, node, settings)?,
            "headers" => headers(context, node, visit, settings)?,
            "ratelimit" => limit_requests(context, node, settings)?,
            "redirectregex" | "redirectscheme" => {
                let target = match kind.as_str() {
                    "redirectregex" => redirect_by_pattern(node, visit)?,
                    _ => redirect_to_scheme(node, visit)?,
                };
                if target.is_some() {
                    context.notes.add(Differs, node, ALWAYS_TEMPORARY);
                    return Ok(target);
                }
            }
            _ => {
                let (level, message) = harmless(&kind).map_err(|message| (node, message))?;
                node.use_all();
                context.notes.add(level, node, message);
            }
        }
    }
    Ok(None)
}

/// Middlewares without an effect on who may see what.
fn harmless(kind: &str) -> Result<(crate::Level, &'static str), String> {
    Ok(match kind {
        "circuitbreaker" | "retry" => (
            Differs,
            "3lisx tries the next server only if no connection is possible",
        ),
        "compress" => (Differs, "responses are not compressed"),
        "contenttype" => (NotNeeded, "3lisx does not change the type of a response"),
        "errors" => (Differs, "the error pages of the backend reach the visitor"),
        "inflightreq" => (
            Differs,
            "there is a limit per client, see connections_per_client in \
             docs/ARCHITECTURE.md#limits",
        ),
        "basicauth" | "digestauth" | "forwardauth" | "ipallowlist" | "ipwhitelist" => {
            return Err("3lisx cannot keep visitors out, so what this protects is left out".into());
        }
        "addprefix" | "replacepath" | "replacepathregex" | "stripprefix" | "stripprefixregex" => {
            return Err("3lisx always forwards the original path".into());
        }
        _ => return Err("3lisx has nothing that corresponds to it".into()),
    })
}

const HEADERS: &[&str] = &[
    "allowedHosts",
    "browserXssFilter",
    "contentSecurityPolicy",
    "contentSecurityPolicyReportOnly",
    "contentTypeNosniff",
    "customBrowserXSSValue",
    "customFrameOptionsValue",
    "customRequestHeaders",
    "customResponseHeaders",
    "forceSTSHeader",
    "frameDeny",
    "permissionsPolicy",
    "referrerPolicy",
    "stsIncludeSubdomains",
    "stsPreload",
    "stsSeconds",
];

fn headers<'a>(
    context: &mut Context<'a>,
    node: &'a Node,
    visit: &Visit,
    settings: &mut Settings,
) -> Result<(), Refusal<'a>> {
    if let Some(hosts) = node.get("allowedHosts") {
        let mut allowed = hosts.texts().into_iter();
        if !allowed.any(|host| host.eq_ignore_ascii_case(visit.host)) {
            return Err((hosts, format!("{:?} is not among them", visit.host)));
        }
    }
    if let Some(requests) = node.get("customRequestHeaders") {
        for (name, header) in requests.entries() {
            header.use_it();
            let message = request_header(name).map_err(|message| (header, message.into()))?;
            context.notes.add(Differs, header, message);
        }
    }

    let is_on = |name| node.get(name).is_some_and(Node::is_true);
    let text = |name| node.get(name)?.text().filter(|text| !text.is_empty());
    let fixed = |name, value: &'static str| is_on(name).then_some(value);
    let frames = text("customFrameOptionsValue").or(fixed("frameDeny", "DENY"));
    let scripts = text("customBrowserXSSValue").or(fixed("browserXssFilter", "1; mode=block"));
    let found = [
        ("X-Frame-Options", frames),
        ("X-XSS-Protection", scripts),
        (
            "X-Content-Type-Options",
            fixed("contentTypeNosniff", "nosniff"),
        ),
        ("Content-Security-Policy", text("contentSecurityPolicy")),
        (
            "Content-Security-Policy-Report-Only",
            text("contentSecurityPolicyReportOnly"),
        ),
        ("Referrer-Policy", text("referrerPolicy")),
        ("Permissions-Policy", text("permissionsPolicy")),
    ];
    for (name, value) in found {
        if let Some(value) = value {
            set(&mut settings.headers, name, value);
        }
    }
    let (subdomains, preload) = (is_on("stsIncludeSubdomains"), is_on("stsPreload"));
    let is_wanted = is_on("forceSTSHeader") || visit.is_https;
    if let Some(seconds) = text("stsSeconds").filter(|s| is_wanted && *s != "0") {
        let mut value = format!("max-age={seconds}");
        value += if subdomains {
            "; includeSubDomains"
        } else {
            ""
        };
        value += if preload { "; preload" } else { "" };
        set(&mut settings.headers, "Strict-Transport-Security", &value);
    }
    if let Some(responses) = node.get("customResponseHeaders") {
        for (name, header) in responses.entries() {
            header.use_it();
            if is_only_from_backends(name) {
                let message = "3lisx would replace the headers of the backend, so this one is \
                               missing";
                context.notes.add(Differs, header, message);
                continue;
            }
            let value = header.text().unwrap_or_default().trim();
            set(&mut settings.headers, name, value);
        }
    }
    Ok(())
}

/// What happens to a header that the backend should get, or why this is not possible.
fn request_header(name: &str) -> Result<&'static str, &'static str> {
    match name.to_ascii_lowercase().as_str() {
        "x-forwarded-for" | "x-forwarded-proto" | "x-forwarded-host" => {
            Ok("3lisx sets this header itself, from the connection of the visitor")
        }
        "forwarded" | "x-forwarded-port" | "x-forwarded-prefix" | "x-real-ip" => {
            Ok("the backend does not get this header")
        }
        _ => Err(
            "the backend would not get this header from 3lisx, but could get a forged one from \
             visitors",
        ),
    }
}

/// Upper and lower case are the same in names of headers. The last middleware wins.
fn set(headers: &mut BTreeMap<String, String>, name: &str, value: &str) {
    headers.retain(|known, _| !known.eq_ignore_ascii_case(name));
    headers.insert(name.into(), value.into());
}

fn limit_body<'a>(
    context: &mut Context<'a>,
    node: &'a Node,
    settings: &mut Settings,
) -> Result<(), Refusal<'a>> {
    let Some(limit) = node.get("maxRequestBodyBytes") else {
        return Ok(());
    };
    let bytes = limit.text().and_then(|text| text.parse::<u64>().ok());
    let bytes = bytes.ok_or_else(|| (limit, "this is not a size".to_owned()))?;
    if bytes == 0 {
        return Ok(());
    }
    if bytes % (1 << 20) != 0 {
        let message = "rounded up to whole MiB";
        context.notes.add(Differs, limit, message);
    }
    let mib = u32::try_from(bytes.div_ceil(1 << 20)).unwrap_or(u32::MAX);
    settings.max_body_mib = Some(settings.max_body_mib.map_or(mib, |known| known.min(mib)));
    Ok(())
}

fn limit_requests<'a>(
    context: &mut Context<'a>,
    node: &'a Node,
    settings: &mut Settings,
) -> Result<(), Refusal<'a>> {
    let number = |name, usual: f64| match node.get(name) {
        Some(node) => {
            let number = node.text().and_then(seconds);
            number.ok_or_else(|| (node, "this is not a number".to_owned()))
        }
        None => Ok(usual),
    };
    let (average, period) = (number("average", 0.0)?, number("period", 1.0)?);
    let burst = number("burst", 1.0)?;
    if average == 0.0 || period == 0.0 {
        return Ok(());
    }
    let rate = average / period;
    let message = match rate.fract() == 0.0 {
        true => "counts for each site on its own",
        false => "counts for each site on its own, rounded up to whole requests per second",
    };
    context.notes.add(Differs, node, message);
    // Numbers that are too large become the largest possible one.
    let whole = |number: f64| number.ceil().max(1.0) as u32;
    settings.limit = Some(RequestLimit {
        requests_per_second: whole(rate),
        burst: whole(burst),
    });
    Ok(())
}

/// `90`, `90s` or `1m30s`.
pub fn seconds(text: &str) -> Option<f64> {
    if let Ok(number) = text.parse::<u32>() {
        return Some(number.into());
    }
    let mut rest = text;
    let mut sum = 0.0;
    while !rest.is_empty() {
        let end = rest.find(|c: char| !c.is_ascii_digit() && c != '.')?;
        let number = rest[..end].parse::<f64>().ok()?;
        rest = &rest[end..];
        let end = rest.find(|c: char| !c.is_alphabetic());
        let (unit, after) = rest.split_at(end.unwrap_or(rest.len()));
        rest = after;
        sum += number
            * match unit {
                "ns" => 1e-9,
                "us" | "µs" => 1e-6,
                "ms" => 1e-3,
                "s" => 1.0,
                "m" => 60.0,
                "h" => 3600.0,
                _ => return None,
            };
    }
    (!text.is_empty()).then_some(sum)
}

fn redirect_to_scheme<'a>(node: &'a Node, visit: &Visit) -> Result<Option<String>, Refusal<'a>> {
    let scheme = node.get("scheme").and_then(Node::text);
    let usual_port = match scheme {
        Some("http") => 80,
        Some("https") => 443,
        _ => return Err((node, "only http and https are possible".into())),
    };
    let port = node.get("port").and_then(Node::text);
    let port = port.filter(|port| !port.is_empty()).map(str::parse::<u16>);
    let port = port
        .transpose()
        .map_err(|_| (node, "this is not a port".into()))?;
    let is_already_there = (scheme == Some("https")) == visit.is_https;
    if is_already_there && port.is_none_or(|port| port == visit.port) {
        return Ok(None);
    }
    let port = port.unwrap_or(usual_port);
    Ok(scheme.map(|scheme| redirect_to(scheme, port)))
}

fn redirect_by_pattern<'a>(node: &'a Node, visit: &Visit) -> Result<Option<String>, Refusal<'a>> {
    let text = |name| node.get(name).and_then(Node::text).unwrap_or_default();
    regex::redirect(text("regex"), text("replacement"), visit).ok_or_else(|| {
        let message = "only a redirect that keeps the whole path is possible";
        (node, message.into())
    })
}
