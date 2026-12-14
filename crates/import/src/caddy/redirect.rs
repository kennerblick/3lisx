use super::Place;
use crate::route::literal;

const CODES: [&str; 8] = [
    "301",
    "302",
    "303",
    "307",
    "308",
    "html",
    "permanent",
    "temporary",
];

/// The target of `redir` as 3lisx writes it.
pub fn target(place: &Place, arguments: &[String]) -> Result<String, &'static str> {
    let target = match arguments {
        [target] => target,
        [target, code] if CODES.contains(&code.as_str()) => target,
        _ => return Err("only a target and the code of a redirect are possible"),
    };
    let target = expand(place, target)?;
    if target.starts_with("http://") || target.starts_with("https://") {
        return Ok(target);
    }
    match target.starts_with('/') && place.has_usual_port() {
        true => Ok(format!("{}://{{host}}{target}", place.scheme())),
        false => Err("only a complete address is possible as the target"),
    }
}

/// Replaces the placeholders of Caddy by those of 3lisx.
fn expand(place: &Place, target: &str) -> Result<String, &'static str> {
    const MESSAGE: &str = "only {host}, {scheme} and {uri} are possible";
    let mut result = String::new();
    let mut rest = target;
    while let Some((before, after)) = rest.split_once('{') {
        let (name, after) = after.split_once('}').ok_or(MESSAGE)?;
        result += literal(before)?;
        result += match name.trim_start_matches("http.request.") {
            "host" => "{host}",
            "hostport" if place.has_usual_port() => "{host}",
            "hostport" => return Err("{hostport} contains a port, {host} of 3lisx does not"),
            "uri" => "{uri}",
            "scheme" => place.scheme(),
            _ => return Err(MESSAGE),
        };
        rest = after;
    }
    Ok(result + literal(rest)?)
}
