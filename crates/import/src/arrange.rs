//! Decides which routes a host can get when another server tries its own ones in an order.

use std::{collections::BTreeMap, ptr};

use elisx_config::RequestLimit;

use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    directive::Directive,
    note::{Notes, Place},
    route::{Action, Path, contains, difference, is_same},
};

/// What is only taken over for a whole site.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Settings {
    pub headers: BTreeMap<String, String>,
    pub limit: Option<RequestLimit>,
    pub max_body_mib: Option<u32>,
}

impl Settings {
    /// Upper and lower case are the same in names of self.headers. The last value wins.
    pub fn set_header(&mut self, name: &str, value: &str) {
        self.headers
            .retain(|known, _| !known.eq_ignore_ascii_case(name));
        self.headers.insert(name.into(), value.into());
    }
}

/// What 3lisx does for a host on one listener.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub routes: Vec<(String, Action)>,
    pub settings: Settings,
    pub doubts: Vec<String>,
}

/// What the other server does with some requests.
pub struct Candidate<'a, P> {
    pub place: &'a P,
    /// How notes call it.
    pub name: String,
    pub path: Path,
    /// There are more conditions, so some requests go elsewhere.
    pub is_partial: bool,
    /// The candidate with the highest one gets a request.
    pub priority: i64,
    /// `None` if it has to be left out.
    pub result: Option<(Action, Settings)>,
}

/// Candidates in the order in which the other server looks at them.
#[derive(Default)]
pub struct Candidates<'a>(pub Vec<Candidate<'a, Directive>>);

impl<'a> Candidates<'a> {
    /// Leaves it out if an earlier one answers all of its requests.
    pub fn add(
        &mut self,
        notes: &mut Notes,
        line: &'a Directive,
        path: &Path,
        is_partial: bool,
        result: Option<(Action, Settings)>,
    ) {
        if let Some(first) = covering(&self.0, path) {
            if !ptr::eq(first.place, line) {
                let message = format!("{} always comes first", first.name);
                notes.add(NotNeeded, line, message);
            }
            return;
        }
        let number = i64::try_from(self.0.len()).unwrap_or(i64::MAX);
        self.0.push(Candidate {
            place: line,
            name: format!("{} in line {}", line.name, line.line),
            path: path.clone(),
            is_partial,
            priority: -number,
            result,
        });
    }

    pub fn covers(&self, path: &Path) -> bool {
        covering(&self.0, path).is_some()
    }
}

struct Kept<'a, P> {
    candidate: &'a Candidate<'a, P>,
    path: String,
    action: &'a Action,
    settings: &'a Settings,
    /// The other server uses it for this path only, 3lisx also for everything below it.
    is_widened: bool,
}

/// The candidate that already answers all requests for a path.
pub fn covering<'c, 'a, P>(
    candidates: &'c [Candidate<'a, P>],
    path: &Path,
) -> Option<&'c Candidate<'a, P>> {
    let mut candidates = candidates.iter();
    candidates.find(|known| !known.is_partial && known.path.contains(path))
}

/// Keeps what can be used. There is a doubt if something else would answer the requests of
/// a candidate that is left out. None of them may cover a later one.
pub fn arrange<P: Place>(notes: &mut Notes, host: &str, candidates: &[Candidate<P>]) -> Answer {
    let mut kept: Vec<Kept<P>> = Vec::new();
    let mut missing = Vec::new();
    for candidate in candidates {
        let Some((action, settings)) = &candidate.result else {
            missing.push(candidate);
            continue;
        };
        let path = candidate.path.text();
        let is_exact = matches!(candidate.path, Path::Exact(_));
        let known = kept.iter().find(|kept| is_same(&kept.path, path));
        if known.is_some_and(|known| known.action == action && known.settings == settings) {
            continue;
        }
        // The route for "/" alone would answer all requests.
        if known.is_some() || (is_exact && path == "/") {
            let message = "3lisx cannot treat this path and those below it differently";
            notes.add(LeftOut, candidate.place, message);
            missing.push(candidate);
            continue;
        }
        if let Some(message) = difference(&candidate.path) {
            notes.add(Differs, candidate.place, message);
        }
        kept.push(Kept {
            candidate,
            path: path.to_owned(),
            action,
            settings,
            is_widened: is_exact,
        });
    }

    let mut doubts = Vec::new();
    for missing in missing {
        let answers = |kept: &&Kept<P>| {
            let is_inside = match &missing.path {
                Path::Exact(_) => false,
                Path::Prefix(path) => kept.path.starts_with(path),
                Path::Below(path) => contains(path, &kept.path),
            };
            let is_first = kept.candidate.priority > missing.priority;
            // A route for `/a/` also answers `/a`.
            let is_refused_without_slash = missing.result.is_none()
                && is_same(&kept.path, missing.path.text())
                && kept.path != missing.path.text();
            let can_be_wrong = !is_first || kept.is_widened || is_refused_without_slash;
            can_be_wrong && (is_inside || contains(&kept.path, missing.path.text()))
        };
        if let Some(kept) = kept.iter().find(answers) {
            let name = &kept.candidate.name;
            let message = format!("requests for {host:?} would reach {name} instead");
            doubts.push(notes.doubt(missing.place, &message));
        }
    }
    let settings = common_settings(notes, &kept);
    let routes = kept
        .into_iter()
        .map(|kept| (kept.path, kept.action.clone()));
    let mut routes: Vec<_> = routes.collect();
    routes.sort_by(|(one, _), (other, _)| one.cmp(other));
    Answer {
        routes,
        settings,
        doubts,
    }
}

/// 3lisx has them for whole sites, so only what all routers want is possible.
fn common_settings<P: Place>(notes: &mut Notes, kept: &[Kept<P>]) -> Settings {
    let mut proxies: Vec<&Kept<P>> = kept.iter().collect();
    proxies.retain(|kept| !matches!(kept.action, Action::Redirect(_)));
    let Some((first, others)) = proxies.split_first() else {
        return kept
            .first()
            .map(|kept| kept.settings.clone())
            .unwrap_or_default();
    };
    let mut common = first.settings.clone();
    for Kept { settings, .. } in others {
        let is_shared =
            |name: &String, value: &mut String| settings.headers.get(name) == Some(value);
        common.headers.retain(is_shared);
        if common.limit != settings.limit {
            common.limit = None;
        }
        // The largest one, because a smaller one would refuse what is allowed now.
        let limits = common.max_body_mib.zip(settings.max_body_mib);
        common.max_body_mib = limits.map(|(one, other)| one.max(other));
    }
    for Kept {
        candidate,
        settings,
        ..
    } in proxies
    {
        if **settings != common {
            let message = "headers and limits are only taken over for a whole site, so those \
                           that other parts of the host do not have are missing; a route can get \
                           a limit by hand";
            notes.add(Differs, candidate.place, message);
        }
    }
    common
}
