//! The targets of redirects.

use super::Place;
use crate::route::{complete, literal};

/// What the regular expressions of a rule found.
#[derive(Default)]
pub struct Found<'a> {
    /// What comes before the part of the path that `$1` contains. `None` if there is no `$1`.
    pub before_first: Option<&'a str>,
    /// `%0`, `%1` and so on.
    pub conditions: &'a [String],
}

/// Whether the status means a redirect. `None` if it is none.
pub fn status(text: &str) -> Option<bool> {
    match text.to_lowercase().as_str() {
        "permanent" | "temp" | "seeother" => Some(true),
        "gone" => Some(false),
        // 304 and others have no target.
        number => {
            let number: u16 = number.parse().ok()?;
            (100..600)
                .contains(&number)
                .then_some([301, 302, 303, 307, 308].contains(&number))
        }
    }
}

/// The target of `Redirect` for everything below a path, to which Apache adds the rest.
/// The second value says whether this rest is lost.
pub fn below(place: &Place, path: &str, target: &str) -> Result<(String, bool), &'static str> {
    let target = literal(target)?;
    let start = target.strip_suffix(path).filter(|_| !target.contains('?'));
    let Some(start) = start else {
        return match path {
            "/" => Err("Apache adds the path without a slash, which leads to wrong addresses"),
            _ => Ok((
                complete(target, place.scheme(), place.has_usual_port())?,
                true,
            )),
        };
    };
    let target = format!("{start}{{uri}}");
    match start.contains("://") {
        true => Ok((target, false)),
        false => Err("this redirect leads to itself"),
    }
}

/// Replaces what Apache inserts by the placeholders of 3lisx.
pub fn expand(place: &Place, target: &str, found: &Found) -> Result<String, &'static str> {
    const MESSAGE: &str = "only the host and the whole path can be inserted";
    let mut result = String::new();
    let mut rest = target;
    while let Some(start) = rest.find(['$', '%']) {
        if result.contains("{uri}") {
            return Err(MESSAGE);
        }
        let (before, after) = rest.split_at(start);
        result += literal(before)?;
        let mut characters = after.chars();
        let kind = characters.next();
        let digit = characters.next().and_then(|c| c.to_digit(10));
        if let Some(digit) = digit {
            rest = characters.as_str();
            match (kind, digit) {
                (Some('%'), digit) => {
                    let text = found.conditions.get(digit as usize).ok_or(MESSAGE)?;
                    result += literal(text)?;
                }
                (_, 0) => result += "{uri}",
                (_, 1) => {
                    let before = found.before_first.ok_or(MESSAGE)?;
                    let start = result.strip_suffix(before).ok_or(MESSAGE)?;
                    result = format!("{start}{{uri}}");
                }
                _ => return Err(MESSAGE),
            }
            continue;
        }
        let (name, after) = after
            .strip_prefix("%{")
            .and_then(|after| after.split_once('}'))
            .ok_or(MESSAGE)?;
        result += match name {
            "SERVER_NAME" => "{host}",
            "HTTP_HOST" if place.has_usual_port() => "{host}",
            "REQUEST_URI" => "{uri}",
            "REQUEST_SCHEME" => place.scheme(),
            _ => return Err(MESSAGE),
        };
        rest = after;
    }
    if !rest.is_empty() && result.contains("{uri}") {
        return Err(MESSAGE);
    }
    result += literal(rest)?;
    if result.contains('?') && result.contains("{uri}") {
        return Err(MESSAGE);
    }
    complete(&result, place.scheme(), place.has_usual_port())
}
