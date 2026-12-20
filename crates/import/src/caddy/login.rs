use elisx_config::{Login, check_login_header};

use super::{Context, Place, known, proxy::address};
use crate::{
    directive::Directive,
    output::{login_for, upstream_for},
};

/// The name of the login for `forward_auth`. It has no login page, because Caddy passes on
/// the redirect of the server instead of having an address of its own.
pub fn convert(
    context: &mut Context,
    place: &Place,
    line: &Directive,
    servers: &[String],
) -> Result<String, String> {
    if !place.is_https() {
        return Err("a login needs HTTPS, otherwise others can read its cookie".into());
    }
    let (mut path, mut headers) = (None, Vec::new());
    for inner in line.children() {
        match inner.name.as_str() {
            "uri" => path = Some(inner.argument(0)),
            "copy_headers" => {
                let names = inner.children().iter();
                // A second word would be another name for the backend.
                if names.clone().any(|line| !line.arguments.is_empty()) {
                    return Err(SAME_NAMES.into());
                }
                headers.extend(inner.arguments.iter().cloned());
                headers.extend(names.map(|line| line.name.clone()));
            }
            _ => return Err(format!("{:?}: {}", inner.name, known::UNKNOWN)),
        }
    }
    // As in `Remote-User>X-User`.
    let is_plain = |name: &String| name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    if !headers.iter().all(is_plain) {
        return Err(SAME_NAMES.into());
    }
    headers
        .iter()
        .try_for_each(|name| check_login_header(name))?;
    let path = path.filter(|path| path.starts_with('/') && !path.contains(['{', '#']));
    let path = path.ok_or("it needs a fixed \"uri\"")?.to_owned();

    let servers = servers.iter().map(|text| address(text, false));
    let mut servers = servers.collect::<Result<Vec<_>, _>>()?;
    servers.sort();
    servers.dedup();
    let first = servers.first().and_then(|first| first.split_once("://"));
    let name = first.ok_or("it has no fixed servers")?.1.to_owned();
    let login = Login {
        name: String::new(),
        upstream: upstream_for(&mut context.upstreams, &name, servers, None),
        path,
        timeout_seconds: Login::default_timeout(),
        headers,
        redirect: None,
    };
    Ok(login_for(&mut context.logins, login))
}

const SAME_NAMES: &str = "the backend can only get headers under the same name";
