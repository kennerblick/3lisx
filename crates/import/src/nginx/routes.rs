use std::mem::take;

use elisx_config::Route;

use super::{
    Context,
    arrange::arrange,
    location::{self, Matcher, ONLY_FOR_SETTINGS},
    login,
    redirect::Origin,
    scope::{Place, Scope},
};
use crate::{
    Level::{Differs, NotNeeded},
    directive::Directive,
};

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
            context.notes.add(NotNeeded, location, ONLY_FOR_SETTINGS);
        } else {
            found.push(location::convert(context, location, scope, place, origin));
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
    arrange(context, scope, &found)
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
