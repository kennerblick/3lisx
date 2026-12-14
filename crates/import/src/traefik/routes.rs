use std::ptr;

use super::{Context, entry::EntryPoint, middleware::Settings, router::Router, rule::Path};
use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    route::{Action, contains, difference, is_same},
};

/// What 3lisx does for a host on one listener.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answer {
    pub routes: Vec<(String, Action)>,
    pub settings: Settings,
    pub doubts: Vec<String>,
}

struct Kept<'r, 'a> {
    router: &'r Router<'a>,
    path: String,
    action: Action,
    settings: Settings,
    /// Traefik uses it for this path only, 3lisx also for everything below it.
    is_widened: bool,
}

struct Missing<'r, 'a> {
    router: &'r Router<'a>,
    path: Path,
}

/// Keeps what can be used. There is a doubt if something else would answer the requests of
/// a router that is left out. The first router that fits gets a request in Traefik.
pub fn arrange<'a>(
    context: &mut Context<'a>,
    entry: &EntryPoint<'a>,
    host: &str,
    routers: &[&Router<'a>],
) -> Answer {
    let mut kept: Vec<Kept> = Vec::new();
    let mut missing = Vec::new();
    let mut doubts = Vec::new();
    let mut complete: Vec<(&Router, &Path)> = Vec::new();
    let cases = routers.iter().flat_map(|router| {
        let cases = router.cases.iter().filter(|case| case.is_for(host));
        cases.map(move |case| (*router, case))
    });
    for (router, case) in cases {
        let path = &case.path;
        if let Some((first, _)) = complete.iter().find(|(_, known)| known.contains(path)) {
            if first.priority == router.priority && !ptr::eq(*first, router) {
                let message = format!("{:?} has the same priority for {host:?}", first.name);
                doubts.push(context.notes.doubt(router.node, &message));
            } else if !ptr::eq(*first, router) {
                router.node.use_all();
                let message = format!("{:?} always comes first for {host:?}", first.name);
                context.notes.add(NotNeeded, router.node, message);
            }
            continue;
        }
        if !case.is_partial {
            complete.push((router, path));
        }
        let first_note = context.notes.count();
        let result = match case.is_partial {
            true => None,
            false => match router.convert(context, entry, host) {
                Ok(result) => Some(result),
                Err((place, message)) => {
                    place.use_all();
                    router.node.use_all();
                    context.notes.add(LeftOut, place, message);
                    context.notes.only_left_out_since(first_note);
                    None
                }
            },
        };
        let left_out = Missing {
            router,
            path: path.clone(),
        };
        let Some((action, settings)) = result else {
            missing.push(left_out);
            continue;
        };
        let text = path.text().to_owned();
        let is_exact = matches!(path, Path::Exact(_));
        let known = kept.iter().find(|kept| is_same(&kept.path, &text));
        if known.is_some_and(|known| known.action == action && known.settings == settings) {
            continue;
        }
        // The route for "/" alone would answer all requests.
        if known.is_some() || (is_exact && text == "/") {
            let message = "3lisx cannot treat this path and those below it differently";
            context.notes.add(LeftOut, router.node, message);
            missing.push(left_out);
            continue;
        }
        if let Some(message) = difference(&text, is_exact) {
            context.notes.add(Differs, router.node, message);
        }
        kept.push(Kept {
            router,
            path: text,
            action,
            settings,
            is_widened: is_exact,
        });
    }

    for Missing { router, path } in missing {
        let answers = |kept: &&Kept| {
            let is_inside = matches!(&path, Path::Prefix(path) if kept.path.starts_with(path));
            let can_be_wrong = kept.router.priority <= router.priority || kept.is_widened;
            can_be_wrong && (is_inside || contains(&kept.path, path.text()))
        };
        if let Some(kept) = kept.iter().find(answers) {
            let message = format!(
                "requests for {host:?} would reach {:?} instead",
                kept.router.name
            );
            doubts.push(context.notes.doubt(router.node, &message));
        }
    }
    let settings = common_settings(context, &kept);
    let mut routes: Vec<_> = kept
        .into_iter()
        .map(|kept| (kept.path, kept.action))
        .collect();
    routes.sort_by(|(one, _), (other, _)| one.cmp(other));
    Answer {
        routes,
        settings,
        doubts,
    }
}

/// 3lisx has them for whole sites, so only what all routers want is possible.
fn common_settings(context: &mut Context, kept: &[Kept]) -> Settings {
    let mut proxies: Vec<&Kept> = kept.iter().collect();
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
        router, settings, ..
    } in proxies
    {
        if *settings != common {
            let message = "headers and limits are only possible for a whole site, so those that \
                           other routers of the host do not have are missing";
            context.notes.add(Differs, router.node, message);
        }
    }
    common
}
