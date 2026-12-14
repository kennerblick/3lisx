use elisx_config::{check_host, check_path};

use super::Place;
use crate::{directive::Directive, output::covers, route::Path};

/// Requests that fit a matcher. Several parts are alternatives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub path: Path,
    /// There are more conditions, so some requests go elsewhere.
    pub is_partial: bool,
}

impl Part {
    pub fn everything() -> Self {
        Self {
            path: Path::everything(),
            is_partial: false,
        }
    }

    /// For conditions that 3lisx does not know. Every request could fit.
    fn unknown() -> Self {
        Self {
            is_partial: true,
            ..Self::everything()
        }
    }

    /// The requests that fit both.
    pub fn and(&self, other: &Self) -> Option<Self> {
        let narrow = match (&self.path, &other.path) {
            (one, other) if other.contains(one) => one,
            (one, other) if one.contains(other) => other,
            _ => return None,
        };
        Some(Self {
            path: narrow.clone(),
            is_partial: self.is_partial || other.is_partial,
        })
    }
}

/// The only condition, if it is a path. Caddy sorts by it.
pub fn single_path<'a>(matcher: Option<&'a str>, definitions: &[&'a Directive]) -> Option<&'a str> {
    let matcher = matcher?;
    if matcher.starts_with('/') {
        return Some(matcher);
    }
    let definition = definitions.iter().find(|line| line.name == matcher)?;
    let (kind, values) = match (&definition.arguments[..], definition.children()) {
        ([kind, values @ ..], _) => (kind, values),
        ([], [line]) => (&line.name, &line.arguments[..]),
        _ => return None,
    };
    match values {
        [path] if kind == "path" => Some(path),
        _ => None,
    }
}

/// Splits a matcher from the other arguments, as in `file_server /files/* browse`.
pub fn split(arguments: &[String]) -> (Option<&str>, &[String]) {
    match arguments.split_first() {
        Some((first, rest)) if first == "*" || first.starts_with(['/', '@']) => (Some(first), rest),
        _ => (None, arguments),
    }
}

/// Finds out which requests of a host a matcher means. `definitions` are the settings of
/// the site, which contain the matchers with a name.
pub fn parts(place: &Place, matcher: Option<&str>, definitions: &[&Directive]) -> Vec<Part> {
    match matcher {
        None | Some("*") => vec![Part::everything()],
        Some(path) if path.starts_with('/') => vec![of_path(path)],
        Some(name) => match definitions.iter().find(|line| line.name == name) {
            Some(definition) => named(place, definition),
            None => vec![Part::unknown()],
        },
    }
}

fn named(place: &Place, definition: &Directive) -> Vec<Part> {
    // Either `@name path /a /b` or a block with one condition in each line.
    let conditions: Vec<(&str, &[String])> = match definition.arguments.split_first() {
        Some((kind, values)) => vec![(kind, values)],
        None => {
            let lines = definition.children().iter();
            lines
                .map(|line| (line.name.as_str(), &line.arguments[..]))
                .collect()
        }
    };
    let values = |wanted: &str| -> Vec<&String> {
        let lines = conditions.iter().filter(|(kind, _)| *kind == wanted);
        lines.flat_map(|(_, values)| values.iter()).collect()
    };
    let has_others = conditions.is_empty()
        || conditions
            .iter()
            .any(|(kind, _)| !["host", "path"].contains(kind));
    let hosts = values("host");
    let is_host_unclear = match &hosts[..] {
        [] => false,
        hosts => match fits(&place.host, hosts) {
            Some(true) => false,
            Some(false) => return Vec::new(),
            None => true,
        },
    };
    let mut parts: Vec<Part> = match &values("path")[..] {
        [] => vec![Part::everything()],
        paths => paths.iter().map(|path| of_path(path)).collect(),
    };
    for part in &mut parts {
        part.is_partial |= has_others || is_host_unclear;
    }
    parts
}

/// Whether the host is one of them. `None` if only some of its requests fit.
fn fits(host: &str, wanted: &[&String]) -> Option<bool> {
    let wanted = wanted.iter().map(|name| name.to_ascii_lowercase());
    let mut result = Some(false);
    for name in wanted {
        if name == host || covers(&name, host) {
            return Some(true);
        }
        // Other hosts below a wildcard are looked at on their own.
        if check_host(&name).is_err() {
            result = None;
        }
    }
    result
}

/// The hosts that conditions mention by name.
pub fn hosts(definitions: &[Directive]) -> Vec<String> {
    let mut hosts = Vec::new();
    for definition in definitions {
        if definition.name.starts_with('@') && definition.argument(0) == "host" {
            hosts.extend(definition.arguments[1..].iter().cloned());
        }
        if definition.name.starts_with('@') {
            let lines = definition.named("host");
            hosts.extend(lines.flat_map(|line| line.arguments.iter().cloned()));
        }
        hosts.extend(self::hosts(definition.children()));
    }
    hosts
        .iter_mut()
        .for_each(|host| host.make_ascii_lowercase());
    hosts.retain(|host| check_host(host).is_ok());
    hosts
}

/// `/a` means only this path, `/a*` everything that begins like it.
fn of_path(pattern: &str) -> Part {
    let (path, is_prefix) = match pattern.strip_suffix('*') {
        Some(path) => (path, true),
        None => (pattern, false),
    };
    if pattern == "*" {
        return Part::everything();
    }
    if path.contains('*') || path.contains(['{', '}']) || check_path(path).is_err() {
        return Part::unknown();
    }
    Part {
        path: match is_prefix {
            true => Path::Prefix(path.into()),
            false => Path::Exact(path.into()),
        },
        is_partial: false,
    }
}
