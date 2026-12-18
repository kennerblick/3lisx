use std::mem::take;

use elisx_config::Route;

use super::{
    Context,
    location::{self, Location, Matcher},
    login,
    redirect::Origin,
    scope::{Place, Scope},
};
use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    directive::Directive,
    route::{Action, Path, contains, difference, is_same},
};

/// How regular expressions for names that begin with a dot start.
const HIDDEN: [&str; 5] = [r"/\.", r"\/\.", r"^/\.", r"(^|/)\.", r"(?:^|/)\."];

struct Kept<'a> {
    setting: &'a Directive,
    route: Route,
    action: Action,
    /// NGINX uses it for this path only, 3lisx also for everything below it.
    is_widened: bool,
}

/// Translates all locations of a server. `scope` gets a doubt if its site must not become
/// active, and the settings of the only location if there is just one.
pub fn convert(
    context: &mut Context,
    server: &Directive,
    scope: &mut Scope,
    origin: &Origin,
) -> Vec<Route> {
    let rest = rest_of_site(context, server, scope);
    let mut all = all_locations(server);
    all.retain(|location| !login::is_only_for_questions(server, location));
    let place = match all.len() + usize::from(rest.is_some()) {
        1 => Place::OnlyLocation,
        _ => Place::Location,
    };
    let blocks = || all.iter().copied().chain([server]);
    let error_pages: Vec<&str> = blocks()
        .flat_map(|block| block.named("error_page"))
        .filter_map(|setting| setting.arguments.last().map(String::as_str))
        .collect();
    let has_backend = blocks().any(|block| block.named("proxy_pass").next().is_some());

    let mut found = Vec::new();
    for location in server.named("location").chain(&rest) {
        if login::is_only_for_questions(server, location) {
            let message = "only for auth_request. Visitors who ask for this path get the answer \
                           of the route around it instead of status 404";
            context.notes.add(Differs, location, message);
            continue;
        }
        let matcher = Matcher::of(location);
        let is_error_page = is_plain_file(location)
            && matches!(&matcher, Matcher::Exact(path) if error_pages.contains(&path.as_str()));
        if is_error_page || matcher == Matcher::Named {
            let message = "only for other settings, visitors do not ask for it";
            context.notes.add(NotNeeded, location, message);
        } else if !has_backend && is_hidden(&matcher) && only_refuses(location) {
            let message = "3lisx never delivers hidden files, except those in /.well-known";
            context.notes.add(NotNeeded, location, message);
        } else {
            location::convert(context, location, scope, place, origin, &mut found);
        }
    }
    if place == Place::OnlyLocation
        && let [only] = &found[..]
        && only.action.is_some()
    {
        let doubts = take(&mut scope.doubts);
        *scope = only.scope.clone();
        scope.doubts = doubts;
    }
    arrange(context, scope, found)
}

/// Also those inside others.
pub fn all_locations(block: &Directive) -> Vec<&Directive> {
    block
        .named("location")
        .flat_map(|location| [vec![location], all_locations(location)].concat())
        .collect()
}

/// NGINX looks for files if no location fits.
fn rest_of_site(context: &mut Context, server: &Directive, scope: &Scope) -> Option<Directive> {
    let everything = Matcher::Prefix("/".into());
    let mut locations = server.named("location");
    if locations.any(|location| Matcher::of(location) == everything) {
        for setting in server.named("try_files") {
            let message = "NGINX never gets there, because the location / comes first";
            context.notes.add(NotNeeded, setting, message);
        }
        return None;
    }
    let files: Vec<Directive> = server.named("try_files").cloned().collect();
    let is_needed = scope.root.is_some() || !files.is_empty();
    is_needed.then(|| Directive {
        name: "server".into(),
        arguments: vec!["/".into()],
        block: Some(files),
        file: server.file.clone(),
        line: server.line,
    })
}

/// Others, for example scripts, could be delivered as text by a wider route.
fn is_plain_file(location: &Directive) -> bool {
    let plain = ["internal", "root"];
    let mut settings = location.children().iter();
    settings.all(|setting| plain.contains(&setting.name.as_str()))
}

fn is_hidden(matcher: &Matcher) -> bool {
    matches!(matcher, Matcher::Pattern(pattern) if HIDDEN.iter().any(|h| pattern.starts_with(h)))
}

/// Whether the location is there to keep visitors out.
fn only_refuses(location: &Directive) -> bool {
    let is_refusal = |s: &Directive| s.argument(0).starts_with('4') && s.argument(0).len() == 3;
    location.named("deny").any(|s| s.argument(0) == "all")
        || location.named("return").any(is_refusal)
}

/// Keeps what can be used. The site must not become active if something else would answer
/// the requests of a location that is left out.
fn arrange(context: &mut Context, scope: &mut Scope, found: Vec<Location>) -> Vec<Route> {
    let mut kept: Vec<Kept> = Vec::new();
    let mut missing = Vec::new();
    let mut patterns = Vec::new();
    for mut location in found {
        let reason = location.missing.take();
        let reason = reason.filter(|reason| !scope.doubts.contains(reason));
        scope.doubts.extend(reason);
        let Some(path) = location.matcher.path().map(str::to_owned) else {
            patterns.push(location);
            continue;
        };
        let Some(action) = location.action.clone() else {
            missing.push((location.setting, path));
            continue;
        };
        let is_exact = matches!(location.matcher, Matcher::Exact(_));
        let same_path = |kept: &&Kept| is_same(&kept.route.path, &path);
        let known = kept.iter().find(same_path);
        if known.is_some_and(|known| known.action == action) {
            continue;
        }
        // The route for "/" alone would answer all requests.
        if known.is_some() || (is_exact && path == "/") {
            let message = "3lisx cannot treat this path and those below it differently";
            context.notes.add(LeftOut, location.setting, message);
            missing.push((location.setting, path));
            continue;
        }
        let compared = match is_exact {
            true => Path::Exact(path.clone()),
            false => Path::Prefix(path.clone()),
        };
        if let Some(message) = difference(&compared) {
            context.notes.add(Differs, location.setting, message);
        }
        kept.push(Kept {
            setting: location.setting,
            route: action.route(path),
            action,
            is_widened: is_exact,
        });
    }
    for (setting, path) in missing {
        let answers = |kept: &&Kept| {
            let route = &kept.route.path;
            contains(route, &path) || (kept.is_widened && contains(&path, route))
        };
        if let Some(kept) = kept.iter().find(answers) {
            let message = format!("its requests would reach {:?} instead", kept.route.path);
            scope.doubt(context, setting, &message);
        }
    }
    doubt_open_neighbours(context, scope, &kept);
    for location in patterns {
        let same_action = |kept: &Kept| {
            let is_single_redirect = kept.is_widened && kept.route.redirect.is_some();
            is_single_redirect || location.action.as_ref() == Some(&kept.action)
        };
        if location.action.is_some() && kept.iter().all(same_action) {
            let message = "regular expressions are not supported, its requests get the same \
                           treatment as all others";
            context.notes.add(Differs, location.setting, message);
        } else if !kept.is_empty() {
            let message = "regular expressions are not supported, so other routes would answer \
                           its requests";
            scope.doubt(context, location.setting, message);
        }
    }
    kept.into_iter().map(|kept| kept.route).collect()
}

/// NGINX compares paths as text, so `/admin` also protects `/admin.php`, and an exact path
/// opens nothing below it. 3lisx would open both if the route around them has no login.
fn doubt_open_neighbours(context: &mut Context, scope: &mut Scope, kept: &[Kept]) {
    for one in kept {
        let around = kept.iter().filter(|other| {
            let (inner, outer) = (&one.route.path, &other.route.path);
            contains(outer, inner) && !is_same(outer, inner)
        });
        let around = around.max_by_key(|other| other.route.path.len());
        let Some(around) = around.filter(|around| around.route.login != one.route.login) else {
            continue;
        };
        let (path, outer) = (&one.route.path, &around.route.path);
        let message = if one.is_widened && around.route.login.is_some() {
            format!("everything below {path:?} would not need the login of {outer:?} any more")
        } else if !one.is_widened && one.route.login.is_some() && !path.ends_with('/') {
            format!("NGINX also protects \"{path}x\", which would reach {outer:?} instead")
        } else {
            continue;
        };
        scope.doubt(context, one.setting, &message);
    }
}
