//! Texts with `%[…]`: targets of redirects, and names of backends from a map.

use regex::NoExpand;

use super::{
    Context, Place,
    host::{Kind, Pattern},
    sample::{Call, Piece, Sample, pieces},
};
use crate::{Level::Differs, directive::Directive, expression::expression, route::literal};

const TOO_COMPLICATED: &str = "only the host and the whole address can be inserted";

/// The text for a host. `None` if it depends on more than that.
pub fn fixed(context: &mut Context, line: &Directive, place: &Place, text: &str) -> Option<String> {
    let values = pieces(text)?.into_iter().map(|piece| match piece {
        Piece::Text(text) => Some(text),
        Piece::Sample(sample) => value(context, line, place, &sample),
    });
    values.collect()
}

/// The hosts in the maps of a text.
pub fn hosts(context: &mut Context, line: &Directive, text: &str) -> Vec<String> {
    let mut hosts = Vec::new();
    for piece in pieces(text).unwrap_or_default() {
        let Piece::Sample(sample) = piece else {
            continue;
        };
        let mut converters = sample.converters.iter().filter(|_| sample.is_host());
        let found = converters.find_map(|call| entries(context, line, call));
        let patterns = found.iter().flatten().map(|(pattern, _)| pattern);
        hosts.extend(patterns.flat_map(Pattern::hosts));
    }
    hosts
}

/// The target of a redirect as 3lisx writes it. `words` start with its kind.
pub fn target(
    context: &mut Context,
    line: &Directive,
    words: &[String],
    place: &Place,
) -> Result<String, &'static str> {
    let [kind, target, options @ ..] = words else {
        return Err(TOO_COMPLICATED);
    };
    for option in options {
        match option.as_str() {
            "drop-query" | "keep-query" | "append-slash" => {
                return Err("3lisx cannot change the address that it adds to the target");
            }
            "set-cookie" | "set-cookie-fmt" | "clear-cookie" => {
                return Err("3lisx cannot set a cookie");
            }
            _ => {}
        }
    }
    let target = expand(context, line, place, target)?;
    let target = match kind.as_str() {
        "scheme" if target == place.scheme() => return Err("this redirect leads to itself"),
        "scheme" => format!("{target}://{{host}}{}{{uri}}", place.unusual_port()),
        "prefix" if target.contains("{uri}") => return Err(TOO_COMPLICATED),
        "prefix" if target == "/" => return Err("this redirect leads to itself"),
        "prefix" => format!("{target}{{uri}}"),
        "location" => target,
        _ => return Err(TOO_COMPLICATED),
    };
    if target.starts_with("http://") || target.starts_with("https://") {
        Ok(target)
    } else if target.starts_with('/') && !target.starts_with("//") {
        Ok(place.origin() + &target)
    } else {
        Err("only a complete address is possible as the target")
    }
}

fn expand(
    context: &mut Context,
    line: &Directive,
    place: &Place,
    text: &str,
) -> Result<String, &'static str> {
    let mut result = String::new();
    for piece in pieces(text).ok_or(TOO_COMPLICATED)? {
        let sample = match piece {
            Piece::Text(text) if text.is_empty() => continue,
            _ if result.contains("{uri}") => return Err(TOO_COMPLICATED),
            Piece::Text(text) => {
                result += literal(&text)?;
                continue;
            }
            Piece::Sample(sample) => sample,
        };
        let is_plain = sample.converters.is_empty() && sample.source.arguments.is_empty();
        match sample.source.name.as_str() {
            "capture.req.uri" | "pathq" | "url" if is_plain => result += "{uri}",
            "path" if is_plain => {
                let message = "the target also gets what follows the ? in the address";
                context.notes.add(Differs, line, message);
                result += "{uri}";
            }
            _ => {
                let mut converters = sample.converters.iter();
                if sample.is_host()
                    && converters.all(|call| call.name == "lower" || call.removes_port())
                {
                    result += "{host}";
                    if sample.can_have_port() {
                        result += &place.unusual_port();
                    }
                } else {
                    let value = value(context, line, place, &sample).ok_or(TOO_COMPLICATED)?;
                    result += literal(&value)?;
                }
            }
        }
    }
    Ok(result)
}

/// What an expression gives for a host.
fn value(
    context: &mut Context,
    line: &Directive,
    place: &Place,
    sample: &Sample,
) -> Option<String> {
    if !sample.is_host() {
        return None;
    }
    let mut can_have_port = sample.source.name.contains("hdr");
    // Set as soon as it is no longer the host itself.
    let mut value = None;
    for call in &sample.converters {
        match call.name.as_str() {
            "lower" => value = value.map(|value: String| value.to_lowercase()),
            _ if call.removes_port() && value.is_none() => can_have_port = false,
            "regsub" if !place.host.starts_with('*') => {
                let own = match can_have_port {
                    true => place.host_with_port(),
                    false => place.host.clone(),
                };
                value = Some(replace(&value.unwrap_or(own), &call.arguments)?);
            }
            _ if value.is_none() => {
                let mut entries = entries(context, line, call)?.into_iter();
                value = loop {
                    match entries.next() {
                        None => break call.arguments.get(1).cloned(),
                        Some((pattern, text)) => match pattern.fits(place, can_have_port) {
                            Some(true) => break Some(text),
                            Some(false) => {}
                            None => return None,
                        },
                    }
                };
                // HAProxy inserts nothing if the map does not contain the host.
                if value.is_none() {
                    return Some(String::new());
                }
            }
            _ => return None,
        }
    }
    match value {
        None if place.host.starts_with('*') => None,
        None if can_have_port => Some(place.host_with_port()),
        None => Some(place.host.clone()),
        value => value,
    }
}

/// The content of `map(<file>)` and its relatives. `None` if it is something else.
fn entries(context: &mut Context, line: &Directive, call: &Call) -> Option<Vec<(Pattern, String)>> {
    let kind = match call.name.split_once('_') {
        None if call.name == "map" => Kind::Exact,
        Some(("map", kind)) if Kind::named(kind) != Kind::Other => Kind::named(kind),
        _ => return None,
    };
    let lines = context.lines(line, call.arguments.first()?)?;
    let entries = lines.iter().map(|line| {
        let (key, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        (Pattern::new(kind, key, false), value.trim().to_owned())
    });
    Some(entries.collect())
}

/// `regsub(<expression>,<text>[,<flags>])`
fn replace(value: &str, arguments: &[String]) -> Option<String> {
    let [pattern, text, flags @ ..] = arguments else {
        return None;
    };
    let flags = flags.concat();
    if text.contains('\\') {
        return None;
    }
    let pattern = expression(pattern, flags.contains('i'))?;
    let most = if flags.contains('g') { 0 } else { 1 };
    Some(pattern.replacen(value, most, NoExpand(text)).into_owned())
}
