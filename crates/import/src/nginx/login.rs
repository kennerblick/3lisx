//! Translates `auth_request` into a login. What does not behave the same is refused, and then
//! the location is left out.

use std::collections::BTreeMap;

use elisx_config::{Login, check_login_header, check_login_page};

use super::{
    Context, known,
    location::{Matcher, OWN},
    routes::all_locations,
    scope::REQUESTED_HOST,
};
use crate::{
    Level::Differs,
    directive::Directive,
    output::{NO_LOGIN_PAGE, login_for},
    route::literal,
};

/// The address that the visitor asked for.
const REQUESTED: [&str; 2] = [
    "$scheme://$http_host$request_uri",
    "$scheme://$host$request_uri",
];

/// These would change who may pass if the location for the question has them.
const DECISIONS: [&str; 7] = [
    "allow",
    "auth_basic",
    "auth_request",
    "deny",
    "limit_except",
    "satisfy",
    "ssl_verify_client",
];

/// What the settings of a block say about the login server.
#[derive(Clone, Default)]
pub struct Question {
    pub setting: Option<Directive>,
    /// `error_page` for status 401.
    pub page: Option<Directive>,
    /// Variables with headers of the answer.
    pub answers: BTreeMap<String, String>,
    /// Settings that give these headers to the backend.
    pub identity: Vec<Directive>,
}

pub struct Translated {
    pub name: String,
    /// What somebody has to add before the site can become active.
    pub missing: Option<String>,
}

type Refusal = (Directive, String);

impl Question {
    /// `auth_request_set $user $upstream_http_remote_user`
    pub fn define(&mut self, setting: &Directive) {
        if let Some(header) = setting.argument(1).strip_prefix("$upstream_http_") {
            let header = header.replace('_', "-").to_ascii_lowercase();
            self.answers.insert(setting.argument(0).into(), header);
        }
    }

    /// Whether the backend gets the header under the same name.
    pub fn is_identity(&self, name: &str, value: &str) -> bool {
        let header = self.answers.get(value);
        header.is_some_and(|header| header.eq_ignore_ascii_case(name))
    }
}

/// `None` if the block has no login.
pub fn translate(
    context: &mut Context,
    question: &Question,
) -> Result<Option<Translated>, Refusal> {
    let (Some(setting), Some(server)) = (&question.setting, context.server.clone()) else {
        return match question.identity.first() {
            Some(header) => {
                let message = "without auth_request, the backend could get a forged one";
                Err((header.clone(), message.into()))
            }
            None => {
                if let (Some(page), Some((level, message))) =
                    (&question.page, known::find("error_page"))
                {
                    context.notes.add(level, page, message);
                }
                Ok(None)
            }
        };
    };
    let refuse = |message: String| (setting.clone(), message);
    let path = setting.argument(0);
    let location = location_for(&server, path)
        .ok_or_else(|| refuse("there is no location with exactly this path".into()))?;
    check_question(location).map_err(refuse)?;
    let (upstream, path) = address(context, &server, location, path).map_err(refuse)?;
    let (redirect, missing) = login_page(context, &server, question)?;

    for header in &question.identity {
        check_login_header(header.argument(0)).map_err(|message| (header.clone(), message))?;
    }
    let names = question.identity.iter().map(|s| s.argument(0).to_owned());
    let login = Login {
        name: String::new(),
        upstream,
        path,
        timeout_seconds: Login::default_timeout(),
        headers: names.collect(),
        redirect,
    };
    let name = login_for(&mut context.logins, login);
    Ok(Some(Translated { name, missing }))
}

/// Whether NGINX only uses the location to ask the login server.
pub fn is_only_for_questions(server: &Directive, location: &Directive) -> bool {
    let matcher = Matcher::of(location);
    let is_asked = |s: &&Directive| matcher.path() == Some(s.argument(0));
    location.named("internal").next().is_some()
        && everywhere(server, "auth_request").iter().any(is_asked)
}

fn location_for<'a>(server: &'a Directive, path: &str) -> Option<&'a Directive> {
    let locations = all_locations(server);
    let find = |wanted: &Matcher| {
        let mut locations = locations.iter().copied();
        locations.find(|location| Matcher::of(location) == *wanted)
    };
    find(&Matcher::Exact(path.into())).or_else(|| find(&Matcher::Prefix(path.into())))
}

/// The server must get the same question from 3lisx.
fn check_question(location: &Directive) -> Result<(), String> {
    for setting in location.children() {
        let name = setting.name.as_str();
        let is_same = match name {
            "internal" | "proxy_pass" | "proxy_pass_request_body" => true,
            "proxy_set_header" => is_sent(setting.argument(0), setting.argument(1)),
            _ if OWN.contains(&name) || DECISIONS.contains(&name) => false,
            _ => known::find(name).is_some(),
        };
        if !is_same {
            let text = format!("{name} {}", setting.argument(0));
            return Err(format!("3lisx cannot ask the login server with {text:?}"));
        }
    }
    Ok(())
}

/// Whether 3lisx sends the header with this value, too.
fn is_sent(name: &str, value: &str) -> bool {
    match name.to_ascii_lowercase().as_str() {
        "host" => REQUESTED_HOST.contains(&value),
        "x-original-url" => REQUESTED.contains(&value),
        "x-original-uri" | "x-forwarded-uri" => value == "$request_uri",
        "x-original-method" | "x-forwarded-method" => value == "$request_method",
        "x-forwarded-proto" => value == "$scheme",
        "x-forwarded-host" => ["$host", "$http_host"].contains(&value),
        "x-forwarded-for" => ["$remote_addr", "$proxy_add_x_forwarded_for"].contains(&value),
        "x-real-ip" => value == "$remote_addr",
        "connection" => true,
        "content-length" | "transfer-encoding" | "upgrade" => value.is_empty(),
        _ => false,
    }
}

/// The upstream and the path of the login server.
fn address(
    context: &mut Context,
    server: &Directive,
    location: &Directive,
    asked: &str,
) -> Result<(String, String), String> {
    let pass = location.named("proxy_pass").next();
    let url = pass.ok_or("its location has no proxy_pass")?.argument(0);
    let url = match url.starts_with('$') {
        true => value_of(server, url, "set").ok_or("the login server has no fixed address")?,
        false => url,
    };
    let host = url.find("://").map_or(0, |scheme| scheme + 3);
    let (base, path) = match url[host..].find('/') {
        Some(slash) => url.split_at(host + slash),
        None => (url, asked),
    };
    if path.contains(['$', '#']) {
        return Err("the login server has no fixed address".into());
    }
    Ok((context.upstreams.find(base, None)?, path.into()))
}

/// Where visitors go who are not logged in, and what is missing.
fn login_page(
    context: &mut Context,
    server: &Directive,
    question: &Question,
) -> Result<(Option<String>, Option<String>), Refusal> {
    let Some(page) = &question.page else {
        return Ok((None, None));
    };
    let refuse = |message: String| (page.clone(), message);
    let target = match &page.arguments[..] {
        [_, target] => target,
        [_, status, target] if status == "=302" || status == "=303" => target,
        _ => return Err(refuse("only a redirect for status 401 is possible".into())),
    };
    let header = question.answers.get(target).map(String::as_str);
    if header == Some("location") {
        return Ok((None, Some(context.notes.doubt(page, NO_LOGIN_PAGE))));
    }

    let mut target = literal(target).map_err(|e| refuse(e.into()))?.to_owned();
    for requested in REQUESTED {
        target = target.replace(requested, "{url}");
    }
    if let Some(start) = target.find('$') {
        let is_end = |c: char| !c.is_ascii_alphanumeric() && c != '_';
        let length = target[start + 1..].find(is_end);
        let end = length.map_or(target.len(), |length| start + 1 + length);
        let name = &target[start..end];
        let is_requested = |kind| {
            let value = value_of(server, name, kind);
            value.is_some_and(|value| REQUESTED.contains(&value))
        };
        if !is_requested("set_escape_uri") && !is_requested("set") {
            let message = format!("{name} does not contain the requested address");
            return Err(refuse(message));
        }
        target.replace_range(start..end, "{url}");
    }
    check_login_page(&target).map_err(refuse)?;
    if target.contains("{url}") {
        let message = "the requested address is always encoded";
        context.notes.add(Differs, page, message);
    }
    Ok((Some(target), None))
}

/// The value that `set` or `set_escape_uri` gives to a variable, if there is only one in the
/// whole server.
fn value_of<'a>(server: &'a Directive, variable: &str, kind: &str) -> Option<&'a str> {
    let settings = ["set", "set_escape_uri"].map(|kind| everywhere(server, kind));
    let mut settings = settings.concat().into_iter();
    let mut settings = settings.by_ref().filter(|s| s.argument(0) == variable);
    let first = settings.next()?;
    let is_same = |s: &Directive| s.name == first.name && s.arguments == first.arguments;
    (first.name == kind && settings.all(is_same)).then(|| first.argument(1))
}

/// All settings with this name, however deep.
fn everywhere<'a>(block: &'a Directive, name: &str) -> Vec<&'a Directive> {
    let inner = block.children().iter();
    let inner = inner.flat_map(|inner| everywhere(inner, name));
    block.named(name).chain(inner).collect()
}
