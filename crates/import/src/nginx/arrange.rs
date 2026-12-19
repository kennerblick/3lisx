//! Decides which routes a server can get. NGINX looks for the longest path first, but then
//! regular expressions win unless the location has `^~`. In 3lisx the longest path always
//! wins, so a route for an ending is repeated for each path that it wins against.

use std::ptr;

use elisx_config::{Route, Scope as Fitting, find_route};

use super::{
    Context,
    ending::Ending,
    location::{Location, Matcher},
    scope::Scope,
};
use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    directive::Directive,
    route::{Action, Path, contains, difference},
};

/// Paths for which NGINX finds the same location before it looks at regular expressions.
struct Area<'a> {
    path: &'a str,
    /// `None` if nothing is configured for them.
    location: Option<&'a Location<'a>>,
    /// Regular expressions, in the order in which NGINX tries them.
    patterns: Vec<&'a Location<'a>>,
}

#[derive(Clone)]
enum Kind {
    Below,
    Exact,
    Ending(String),
}

struct Kept<'a> {
    setting: &'a Directive,
    action: &'a Action,
    route: Route,
    fitting: Fitting,
}

struct Missing<'a> {
    location: &'a Location<'a>,
    path: &'a str,
    kind: Kind,
}

/// An ending with the first location for it.
struct Found<'a> {
    path: &'a str,
    ending: &'a str,
    matcher: &'a Ending,
    action: Option<&'a Action>,
}

#[derive(Default)]
struct Arrangement<'a> {
    kept: Vec<Kept<'a>>,
    missing: Vec<Missing<'a>>,
    used_patterns: Vec<&'a Directive>,
}

/// Keeps what can be used. The site must not become active if something else would answer
/// the requests of a location that is left out.
pub fn arrange(context: &mut Context, scope: &mut Scope, found: &[Location]) -> Vec<Route> {
    doubt_unreachable(context, scope, found);
    let areas = areas(found);
    let mut result = Arrangement::default();
    for area in &areas {
        if let Some(location) = area.location {
            result.add_path(context, location, area.path);
        }
        result.add_patterns(context, scope, area, &areas);
    }
    result.doubt_missing(context, scope);
    result.doubt_open_neighbours(context, scope);
    for location in all(found) {
        let reason = location.missing.clone();
        let reason = reason.filter(|reason| !scope.doubts.contains(reason));
        scope.doubts.extend(reason);
        let mut used = result.used_patterns.iter();
        let is_ending = matches!(location.matcher, Matcher::Ending(_));
        if is_ending && !used.any(|setting| ptr::eq(*setting, location.setting)) {
            let message = "NGINX never gets there, because others come first";
            context.notes.add(NotNeeded, location.setting, message);
        }
    }
    result.kept.into_iter().map(|kept| kept.route).collect()
}

impl<'a> Arrangement<'a> {
    fn add_path(&mut self, context: &mut Context, location: &'a Location, path: &'a str) {
        let kind = match location.matcher {
            Matcher::Exact(_) => Kind::Exact,
            _ => Kind::Below,
        };
        if location.action.is_some()
            && matches!(kind, Kind::Below)
            && let Some(message) = difference(&Path::Prefix(path.into()))
        {
            context.notes.add(Differs, location.setting, message);
        }
        self.add(context, location, path, kind);
    }

    fn add(&mut self, context: &mut Context, location: &'a Location, path: &'a str, kind: Kind) {
        let missing = Missing {
            location,
            path,
            kind: kind.clone(),
        };
        let Some(action) = &location.action else {
            self.missing.push(missing);
            return;
        };
        let mut route = action.route(path.into());
        match kind {
            Kind::Below => {}
            Kind::Exact => route.exact = true,
            Kind::Ending(ending) => route.ending = Some(ending),
        }
        let index = &location.scope.index;
        if route.root.is_some() && route.ending.is_none() && *index != ["index.html"] {
            route.index = Some(index.clone());
        }
        let fitting = Fitting::of(&route);
        match self.kept.iter().find(|kept| kept.fitting == fitting) {
            Some(known) if known.action == action => {}
            Some(_) => {
                let message = "3lisx cannot treat a path with and without a slash differently";
                context.notes.add(LeftOut, location.setting, message);
                self.missing.push(missing);
            }
            None => self.kept.push(Kept {
                setting: location.setting,
                action,
                route,
                fitting,
            }),
        }
    }

    fn add_patterns(
        &mut self,
        context: &mut Context,
        scope: &mut Scope,
        area: &Area<'a>,
        areas: &[Area<'a>],
    ) {
        let own = area.location.and_then(|location| location.action.as_ref());
        let mut found: Vec<Found<'a>> = Vec::new();
        let mut comes_after_hidden = false;
        let mut comes_after_other = false;
        for &pattern in &area.patterns {
            let setting = pattern.setting;
            let action = pattern.action.as_ref();
            match &pattern.matcher {
                Matcher::Ending(ending) => {
                    let Some(path) = area.place_of(ending, areas) else {
                        continue;
                    };
                    let is_new = self.add_endings(context, scope, area, path, pattern, &mut found);
                    let is_open = is_new && action.is_some_and(Action::forwards);
                    if comes_after_hidden && is_open {
                        let message = "its backend would also get requests for hidden files, \
                                       which an earlier location refuses";
                        scope.doubt(context, setting, message);
                    }
                    if comes_after_other && is_new && action.is_some() && action != own {
                        let message = "an earlier regular expression fits some of its requests";
                        scope.doubt(context, setting, message);
                    }
                }
                Matcher::Hidden if own.is_some_and(Action::forwards) => {
                    let message = "a backend would get these requests";
                    scope.doubt(context, setting, message);
                }
                Matcher::Hidden => {
                    let message = "3lisx never delivers hidden files, except those in /.well-known";
                    context.notes.add(NotNeeded, setting, message);
                    comes_after_hidden = true;
                }
                _ if own.is_some() && action == own => {
                    let message = "such regular expressions are not supported, its requests get \
                                   the same treatment as those around it";
                    context.notes.add(Differs, setting, message);
                    comes_after_other = true;
                }
                _ if own.is_some() => {
                    let message = "such regular expressions are not supported, so other routes \
                                   would answer its requests";
                    scope.doubt(context, setting, message);
                }
                _ => {
                    let message = "such regular expressions are not supported";
                    context.notes.add(LeftOut, setting, message);
                    comes_after_other = true;
                }
            }
        }
        doubt_mixed_logins(context, scope, area, &found);
    }

    /// Whether the pattern is the first one for one of its endings.
    fn add_endings(
        &mut self,
        context: &mut Context,
        scope: &mut Scope,
        area: &Area<'a>,
        path: &'a str,
        pattern: &'a Location<'a>,
        found: &mut Vec<Found<'a>>,
    ) -> bool {
        let Matcher::Ending(matcher) = &pattern.matcher else {
            return false;
        };
        let own = area.location.and_then(|location| location.action.as_ref());
        let action = pattern.action.as_ref();
        let mut is_new = false;
        for ending in &matcher.endings {
            let mut earlier = found.iter();
            let earlier = earlier.find(|f| f.ending == *ending && contains(f.path, path));
            if let Some(earlier) = earlier {
                if !earlier.matcher.includes(matcher) && access(earlier.action) != access(action) {
                    let message = format!("the route for an earlier {ending:?} fits more here");
                    scope.doubt(context, pattern.setting, &message);
                }
                continue;
            }
            is_new = true;
            found.push(Found {
                path,
                ending,
                matcher,
                action,
            });
            if path == area.path && own.is_some() && own == action {
                continue;
            }
            self.add(context, pattern, path, Kind::Ending(ending.clone()));
            let is_protected = area.location.is_some() && access(own) != Some(None);
            if !matcher.is_complete()
                && action.is_some()
                && is_protected
                && access(own) != access(action)
            {
                let message = format!(
                    "3lisx also uses it for \"/a{}\" and \"/a{ending}/b\", which NGINX protects",
                    ending.to_ascii_uppercase()
                );
                scope.doubt(context, pattern.setting, &message);
            }
        }
        if is_new {
            self.used_patterns.push(pattern.setting);
        }
        is_new
    }

    fn doubt_missing(&self, context: &mut Context, scope: &mut Scope) {
        for Missing {
            location,
            path,
            kind,
        } in &self.missing
        {
            let answers = |kept: &&Kept| {
                let is_ending = match (kind, &kept.route.ending) {
                    (_, None) => true,
                    (Kind::Ending(own), Some(ending)) => own == ending,
                    // Otherwise, the ending has a route of its own here.
                    (_, Some(_)) => location.is_final(),
                };
                is_ending && !kept.route.exact && contains(&kept.route.path, path)
            };
            let answering = match kind {
                Kind::Exact => self.answering(path),
                _ => self.kept.iter().find(answers),
            };
            if let Some(kept) = answering {
                let message = format!("its requests would reach {:?} instead", kept.route.title());
                scope.doubt(context, location.setting, &message);
            }
        }
    }

    /// NGINX compares paths as text, so `/admin` also protects `/admin.php`. 3lisx would open
    /// it if the route around it has no login.
    fn doubt_open_neighbours(&self, context: &mut Context, scope: &mut Scope) {
        for kept in &self.kept {
            let path = &kept.route.path;
            if kept.route.exact || kept.action.login().is_none() || path.ends_with('/') {
                continue;
            }
            let own = kept.route.ending.as_deref().unwrap_or("");
            // With `^~`, NGINX does not look at endings here.
            let is_final = kept.setting.argument(0).starts_with("^~");
            let all = self.kept.iter().filter(|_| is_final);
            let endings = all.filter_map(|kept| kept.route.ending.as_deref());
            for ending in [own].into_iter().chain(endings) {
                let neighbour = format!("{path}x{ending}");
                if let Some(other) = self.answering(&neighbour)
                    && other.action.login() != kept.action.login()
                {
                    let other = other.route.title();
                    let message =
                        format!("NGINX also protects {neighbour:?}, which would reach {other:?}");
                    scope.doubt(context, kept.setting, &message);
                }
            }
        }
    }

    fn answering(&self, path: &str) -> Option<&Kept<'a>> {
        find_route(&self.kept, |kept| &kept.fitting, path.as_bytes())
    }
}

impl<'a> Area<'a> {
    /// Where the route for the ending belongs. `None` if it is the matter of another area.
    fn place_of(&self, ending: &'a Ending, areas: &[Area]) -> Option<&'a str> {
        if contains(&ending.below, self.path) {
            return Some(self.path);
        }
        let is_nearer = |area: &Area| {
            area.path.len() > self.path.len()
                && !area.is_exact()
                && contains(area.path, &ending.below)
        };
        let is_here = contains(self.path, &ending.below) && !areas.iter().any(is_nearer);
        is_here.then_some(&ending.below)
    }

    fn is_exact(&self) -> bool {
        let matcher = self.location.map(|location| &location.matcher);
        matches!(matcher, Some(Matcher::Exact(_)))
    }
}

/// `None` if nobody gets access, `Some(None)` if everybody does.
fn access(action: Option<&Action>) -> Option<Option<&str>> {
    action.map(Action::login)
}

/// A path can contain several endings, as in `/a.css/b.php`. 3lisx uses the first one, NGINX
/// the first location.
fn doubt_mixed_logins(context: &mut Context, scope: &mut Scope, area: &Area, found: &[Found]) {
    let Some((first, others)) = found.split_first() else {
        return;
    };
    let is_mixed = |other: &&Found| {
        other.ending != first.ending && access(other.action) != access(first.action)
    };
    if let Some(other) = others.iter().find(is_mixed) {
        let path = area.path.trim_end_matches('/');
        let message = format!(
            "3lisx would treat \"{path}/a{}/b{}\" like the first ending, which has another login",
            first.ending, other.ending
        );
        let location = area.patterns.first().map(|pattern| pattern.setting);
        if let Some(setting) = location {
            scope.doubt(context, setting, &message);
        }
    }
}

/// NGINX looks for the longest path among neighbours and only then inside of it.
fn doubt_unreachable(context: &mut Context, scope: &mut Scope, level: &[Location]) {
    for outer in level {
        for inner in all(&outer.inner) {
            let comes_first = |other: &Location| {
                let paths = (
                    outer.matcher.path(),
                    other.matcher.path(),
                    inner.matcher.path(),
                );
                let (Some(outer), Matcher::Prefix(_), Some(inner)) =
                    (paths.0, &other.matcher, paths.2)
                else {
                    return false;
                };
                let path = paths.1.unwrap_or_default();
                path.len() > outer.len() && path.starts_with(outer) && inner.starts_with(path)
            };
            if level.iter().any(comes_first) {
                let message = "NGINX never gets there, because a longer path comes first";
                scope.doubt(context, inner.setting, message);
            }
        }
        doubt_unreachable(context, scope, &outer.inner);
    }
}

fn areas<'a>(found: &'a [Location<'a>]) -> Vec<Area<'a>> {
    let mut areas = Vec::new();
    collect(found, &[], &mut areas);
    let everything = Matcher::Prefix("/".into());
    if !found.iter().any(|location| location.matcher == everything) {
        areas.push(Area {
            path: "/",
            location: None,
            patterns: patterns(found).collect(),
        });
    }
    areas
}

/// `around` are the regular expressions that also count for this level.
fn collect<'a>(level: &'a [Location<'a>], around: &[&'a Location<'a>], areas: &mut Vec<Area<'a>>) {
    let visible: Vec<_> = patterns(level).chain(around.iter().copied()).collect();
    for location in level {
        let Some(path) = location.matcher.path() else {
            continue;
        };
        let visible = match location.is_final() {
            true => &[],
            false => &visible[..],
        };
        collect(&location.inner, visible, areas);
        let patterns = patterns(&location.inner).chain(visible.iter().copied());
        areas.push(Area {
            path,
            location: Some(location),
            patterns: patterns.collect(),
        });
    }
}

fn patterns<'a>(level: &'a [Location<'a>]) -> impl Iterator<Item = &'a Location<'a>> {
    level.iter().filter(|l| l.matcher.path().is_none())
}

/// Also those inside others.
fn all<'a>(level: &'a [Location<'a>]) -> Vec<&'a Location<'a>> {
    let inner = |location: &'a Location<'a>| [vec![location], all(&location.inner)].concat();
    level.iter().flat_map(inner).collect()
}
