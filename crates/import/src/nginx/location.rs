use elisx_config::{Route, check_path};

use super::{
    Context,
    parser::Directive,
    redirect::{ALWAYS_TEMPORARY, Origin, Reply},
    scope::{Place, Scope, is_fixed_path},
};
use crate::Level::{Differs, LeftOut};

/// Settings that belong to this module, all others to `scope`.
const OWN: [&str; 12] = [
    "alias",
    "fastcgi_pass",
    "grpc_pass",
    "if",
    "location",
    "memcached_pass",
    "proxy_pass",
    "return",
    "rewrite",
    "scgi_pass",
    "try_files",
    "uwsgi_pass",
];

/// Which requests a location is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Matcher {
    Exact(String),
    Prefix(String),
    /// A regular expression.
    Pattern(String),
    /// Only for other settings, as in `@name`.
    Named,
}

impl Matcher {
    pub fn of(location: &Directive) -> Self {
        // NGINX also accepts them without a space in between.
        let text = location.arguments.concat();
        if let Some(path) = text.strip_prefix("^~") {
            Self::Prefix(path.into())
        } else if let Some(path) = text.strip_prefix('=') {
            Self::Exact(path.into())
        } else if let Some(pattern) = text.strip_prefix("~*").or(text.strip_prefix('~')) {
            Self::Pattern(pattern.into())
        } else if text.starts_with('@') {
            Self::Named
        } else {
            Self::Prefix(text)
        }
    }

    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Exact(path) | Self::Prefix(path) => Some(path),
            Self::Pattern(_) | Self::Named => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Upstream(String),
    Root(String),
    Redirect(String),
}

impl Action {
    pub fn route(&self, path: String) -> Route {
        let mut route = Route {
            path,
            upstream: None,
            root: None,
            redirect: None,
        };
        match self {
            Self::Upstream(name) => route.upstream = Some(name.clone()),
            Self::Root(directory) => route.root = Some(directory.clone()),
            Self::Redirect(target) => route.redirect = Some(target.clone()),
        }
        route
    }
}

pub struct Location<'a> {
    pub setting: &'a Directive,
    pub matcher: Matcher,
    /// `None` if 3lisx cannot do what the location does.
    pub action: Option<Action>,
    pub scope: Scope,
}

/// Translates a location and those inside it.
pub fn convert<'a>(
    context: &mut Context,
    setting: &'a Directive,
    outer: &Scope,
    place: Place,
    origin: &Origin,
    result: &mut Vec<Location<'a>>,
) {
    let first_note = context.notes.0.len();
    let matcher = Matcher::of(setting);
    // Doubts about the whole server do not concern a single location.
    let mut outer = outer.clone();
    outer.doubts.clear();
    let settings = setting.children().iter();
    let settings = settings.filter(|s| !OWN.contains(&s.name.as_str()));
    let mut scope = outer.enter(context, settings, place);
    let mut action = find_action(context, setting, &matcher, &mut scope, origin);
    if let Some(Err(message)) = matcher.path().map(check_path) {
        scope.doubt(context, setting, &message);
    }
    if scope.is_protected() || !scope.doubts.is_empty() {
        action = None;
        // What else differs in it does not matter any more.
        let mut own_notes = context.notes.0.split_off(first_note);
        own_notes.retain(|note| note.level == LeftOut);
        context.notes.0.extend(own_notes);
    }
    for inner in setting.named("location") {
        convert(context, inner, &scope, place, origin, result);
    }
    result.push(Location {
        setting,
        matcher,
        action,
        scope,
    });
}

/// Finds out who answers. A doubt in `scope` means that 3lisx cannot do it.
fn find_action(
    context: &mut Context,
    location: &Directive,
    matcher: &Matcher,
    scope: &mut Scope,
    origin: &Origin,
) -> Option<Action> {
    let mut root = scope.root.clone();
    let mut backend = None;
    for setting in location.children() {
        let mut refuse = |message: &str| scope.doubt(context, setting, message);
        match setting.name.as_str() {
            "return" | "rewrite" => {
                let reply = match setting.name.as_str() {
                    "return" => origin.reply(setting),
                    _ => origin.rewrite(setting),
                };
                match reply {
                    // NGINX looks no further either.
                    Ok(Reply::Redirect(target)) => {
                        context.notes.add(Differs, setting, ALWAYS_TEMPORARY);
                        return Some(Action::Redirect(target));
                    }
                    Ok(Reply::Status) => refuse("a fixed answer is not possible"),
                    Err(message) => refuse(message),
                }
            }
            "if" => refuse("conditions are not supported"),
            "proxy_pass" => {
                let url = setting.argument(0);
                match context.upstreams.find(url, matcher.path()) {
                    Ok(name) => {
                        explain_backend(context, setting, scope);
                        backend = Some(Action::Upstream(name));
                    }
                    Err(message) => scope.doubt(context, setting, &message),
                }
            }
            "alias" => match root_for(setting.argument(0), matcher) {
                Some(directory) => root = Some(directory),
                None => refuse(
                    "the directory must be absolute and end with the path of the location, \
                     because 3lisx appends the whole path",
                ),
            },
            "try_files" => explain_fallback(context, setting, scope),
            "fastcgi_pass" | "grpc_pass" | "memcached_pass" | "scgi_pass" | "uwsgi_pass" => {
                refuse("only backends that speak HTTP are supported");
            }
            _ => {}
        }
    }
    if backend.is_some() && location.named("try_files").next().is_some() {
        let message = "either files or a backend are possible, not both";
        scope.doubt(context, location, message);
    }
    let action = backend.or(root.map(Action::Root));
    if action.is_none() && scope.doubts.is_empty() {
        let message = "there is no usable directory for its files";
        scope.doubt(context, location, message);
    }
    action
}

/// The directory to which 3lisx can append the whole path.
fn root_for(alias: &str, matcher: &Matcher) -> Option<String> {
    let root = alias.strip_suffix(matcher.path()?)?;
    let root = if root.is_empty() { "/" } else { root };
    is_fixed_path(alias).then(|| root.to_owned())
}

fn explain_backend(context: &mut Context, setting: &Directive, scope: &Scope) {
    if !scope.keeps_host {
        let message = "the backend gets the host that the visitor asked for, not its own";
        context.notes.add(Differs, setting, message);
    }
    if setting.argument(0).starts_with("https://") {
        let message = "the backend needs TLS 1.3 and a certificate that this system trusts";
        context.notes.add(Differs, setting, message);
    }
}

/// 3lisx looks for the file, then for the directory, then answers with status 404.
fn explain_fallback(context: &mut Context, setting: &Directive, scope: &mut Scope) {
    let Some((fallback, files)) = setting.arguments.split_last() else {
        return;
    };
    let only_requested = files.iter().all(|file| file == "$uri" || file == "$uri/");
    let is_usual = files.first().is_some_and(|file| file == "$uri") && only_requested;
    if !is_usual || fallback.starts_with('@') {
        let message = "only files with the requested name can be delivered";
        scope.doubt(context, setting, message);
    } else if fallback != "=404" {
        let message = "missing files lead to status 404, nothing else takes their place";
        context.notes.add(Differs, setting, message);
    }
}
