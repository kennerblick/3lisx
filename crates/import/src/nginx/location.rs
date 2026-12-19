use elisx_config::{check_path, is_program};

use super::{
    Context,
    ending::Ending,
    login,
    redirect::{Origin, Reply},
    scope::{Place, Scope, is_fixed_path},
    script,
};
use crate::{
    Level::{Differs, NotNeeded},
    directive::Directive,
    route::{ALWAYS_TEMPORARY, Action},
};

/// Settings that belong to this module, all others to `scope`.
pub const OWN: [&str; 12] = [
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

/// How regular expressions for names that begin with a dot start.
const HIDDEN: [&str; 5] = [r"/\.", r"\/\.", r"^/\.", r"(^|/)\.", r"(?:^|/)\."];

pub const ONLY_FOR_SETTINGS: &str = "only for other settings, visitors do not ask for it";

/// Which requests a location is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Matcher {
    Exact(String),
    Prefix(String),
    /// A regular expression for files like `.php`.
    Ending(Ending),
    /// Keeps visitors out of files whose names begin with a dot.
    Hidden,
    /// Another regular expression.
    Pattern,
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
        } else if let Some(pattern) = text.strip_prefix("~*") {
            Self::of_pattern(location, pattern, true)
        } else if let Some(pattern) = text.strip_prefix('~') {
            Self::of_pattern(location, pattern, false)
        } else if text.starts_with('@') {
            Self::Named
        } else {
            Self::Prefix(text)
        }
    }

    fn of_pattern(location: &Directive, pattern: &str, ignores_case: bool) -> Self {
        let is_hidden = HIDDEN.iter().any(|start| pattern.starts_with(start));
        match Ending::read(pattern, ignores_case) {
            Some(ending) => Self::Ending(ending),
            None if is_hidden && only_refuses(location) => Self::Hidden,
            None => Self::Pattern,
        }
    }

    pub fn path(&self) -> Option<&str> {
        match self {
            Self::Exact(path) | Self::Prefix(path) => Some(path),
            Self::Ending(_) | Self::Hidden | Self::Pattern | Self::Named => None,
        }
    }
}

/// Whether the location is there to keep visitors out.
fn only_refuses(location: &Directive) -> bool {
    let is_refusal = |s: &Directive| s.argument(0).starts_with('4') && s.argument(0).len() == 3;
    location.named("deny").any(|s| s.argument(0) == "all")
        || location.named("return").any(is_refusal)
}

pub struct Location<'a> {
    pub setting: &'a Directive,
    pub matcher: Matcher,
    /// `None` if 3lisx cannot do what the location does.
    pub action: Option<Action>,
    pub scope: Scope,
    /// What somebody has to add before its site can become active.
    pub missing: Option<String>,
    /// Those inside it.
    pub inner: Vec<Location<'a>>,
}

impl Location<'_> {
    /// NGINX then looks at no regular expression around it.
    pub fn is_final(&self) -> bool {
        let first = self.setting.argument(0);
        matches!(self.matcher, Matcher::Exact(_)) || first.starts_with("^~")
    }
}

/// Translates a location and those inside it.
pub fn convert<'a>(
    context: &mut Context,
    setting: &'a Directive,
    outer: &Scope,
    place: Place,
    origin: &Origin,
) -> Location<'a> {
    let first_note = context.notes.count();
    let matcher = Matcher::of(setting);
    // Doubts about the whole server do not concern a single location.
    let mut outer = outer.clone();
    outer.doubts.clear();
    let settings = setting.children().iter();
    let settings = settings.filter(|s| !OWN.contains(&s.name.as_str()));
    let mut scope = outer.enter(context, settings, place);
    if matcher.path().is_none()
        && let Some(inner) = setting.named("location").next()
    {
        let message = "only possible inside a location with a path";
        scope.doubt(context, inner, message);
    }
    let mut action = find_action(context, setting, &matcher, &mut scope, origin);
    if let Some(Err(message)) = matcher.path().map(check_path) {
        scope.doubt(context, setting, &message);
    }
    let mut missing = None;
    match login::translate(context, &scope.login) {
        Ok(Some(login)) => {
            action = action.map(|action| action.protected_by(Some(login.name)));
            missing = login.missing;
        }
        Ok(None) => {}
        Err((setting, message)) => scope.doubt(context, &setting, &message),
    }
    if matcher == Matcher::Hidden {
        action = None;
        context.notes.forget_since(first_note);
    } else if scope.is_protected() || !scope.doubts.is_empty() {
        action = None;
        context.notes.only_left_out_since(first_note);
    }
    if setting.named("alias").next().is_some() {
        // Its files are elsewhere, also for those inside.
        scope.root = None;
    }
    let mut inner = Vec::new();
    if matcher.path().is_some() {
        for setting in setting.named("location") {
            if Matcher::of(setting) == Matcher::Named {
                context.notes.add(NotNeeded, setting, ONLY_FOR_SETTINGS);
            } else {
                inner.push(convert(context, setting, &scope, place, origin));
            }
        }
    }
    Location {
        setting,
        matcher,
        action,
        scope,
        missing,
        inner,
    }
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
    let is_script = location.named("fastcgi_pass").next().is_some();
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
            "try_files" if is_script => {}
            "try_files" => explain_fallback(context, setting, scope),
            "fastcgi_pass" => {
                backend = script::translate(context, setting, location, matcher, scope);
            }
            "grpc_pass" | "memcached_pass" | "scgi_pass" | "uwsgi_pass" => {
                refuse("only backends that speak HTTP or FastCGI are supported");
            }
            _ => {}
        }
    }
    if backend.is_some() && !is_script && location.named("try_files").next().is_some() {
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

/// `index.php` in `/index.php?q=$uri`.
fn file_name(address: &str) -> &str {
    let path = address.split('?').next().unwrap_or_default();
    path.rsplit('/').next().unwrap_or_default()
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
    } else if is_program(file_name(fallback), &[]) {
        let message = "a script cannot answer for missing files";
        scope.doubt(context, setting, message);
    } else if fallback != "=404" {
        let message = "missing files lead to status 404, nothing else takes their place";
        context.notes.add(Differs, setting, message);
    }
}
