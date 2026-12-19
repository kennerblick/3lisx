use std::collections::{BTreeSet, HashSet};

use crate::{Config, HostMap, Problem, Route, Scope, Severity, Site, find_route};

/// Warns about routes that are open to everybody in `new`, although a login protected the
/// same paths or the same target in `old`.
pub fn lost_protection(old: &Config, new: &Config) -> Vec<Problem> {
    let (protected, open) = (targets(old, true), targets(old, false));
    let only_protected = |route| {
        let target = target(new, route);
        target.is_some_and(|target| protected.contains(&target) && !open.contains(&target))
    };

    let mut warnings = Vec::new();
    let old = &scoped(old);
    for (i, site) in scoped(new).iter().enumerate() {
        for (j, (_, route)) in site.routes.iter().enumerate() {
            if site.needs_login(route) {
                continue;
            }
            let message = if let Some(path) = opened_path(old, site, route) {
                format!("{path:?} needed a login until now and will be open to everybody")
            } else if only_protected(route) {
                "open to everybody, but until now its target always needed a login".into()
            } else {
                continue;
            };
            warnings.push(Problem {
                severity: Severity::Warning,
                at: format!("site[{i}].route[{j}]"),
                message,
            });
        }
    }
    warnings
}

/// Where the requests go, whatever the upstream is called.
#[derive(PartialEq, Eq, Hash)]
enum Target<'a> {
    Servers(Vec<&'a str>),
    Root(&'a str),
}

/// The targets of all routes with or without a login.
fn targets(config: &Config, is_protected: bool) -> HashSet<Target<'_>> {
    let routes = config.sites.iter().flat_map(|site| {
        let routes = site.routes.iter();
        routes.filter(move |route| site.login_of(route).is_some() == is_protected)
    });
    routes.filter_map(|route| target(config, route)).collect()
}

fn target<'a>(config: &'a Config, route: &'a Route) -> Option<Target<'a>> {
    if let Some(root) = &route.root {
        return Some(Target::Root(root.trim_end_matches('/')));
    }
    let name = route.upstream.as_ref()?;
    let upstream = config.upstreams.iter().find(|u| u.name == *name)?;
    let mut servers: Vec<&str> = upstream.servers.iter().map(String::as_str).collect();
    servers.sort_unstable();
    Some(Target::Servers(servers))
}

/// A site whose routes are ready for `find_route`.
struct ScopedSite<'a> {
    site: &'a Site,
    routes: Vec<(Scope, &'a Route)>,
}

impl ScopedSite<'_> {
    fn needs_login(&self, route: &Route) -> bool {
        self.site.login_of(route).is_some()
    }

    fn answering(&self, path: &str) -> Option<&(Scope, &Route)> {
        find_route(&self.routes, |(scope, _)| scope, path.as_bytes())
    }
}

fn scoped(config: &Config) -> Vec<ScopedSite<'_>> {
    let sites = config.sites.iter().map(|site| ScopedSite {
        site,
        routes: site.routes.iter().map(|r| (Scope::of(r), r)).collect(),
    });
    sites.collect()
}

/// A path that the route of `site` answers and that needed a login for one of its hosts.
fn opened_path(old: &[ScopedSite<'_>], site: &ScopedSite<'_>, route: &Route) -> Option<String> {
    for listener in &site.site.listeners {
        let sites = old.iter().filter(|s| s.site.listeners.contains(listener));
        let sites: HostMap<&ScopedSite<'_>> = sites
            .flat_map(|site| site.site.hosts.iter().map(move |host| (host.clone(), site)))
            .collect();
        for before in site.site.hosts.iter().filter_map(|host| sites.get(host)) {
            let is_answered = |path: &String| {
                let found = site.answering(path);
                found.is_some_and(|(scope, _)| *scope == Scope::of(route))
            };
            let needed_login = |path: &String| {
                let found = before.answering(path);
                found.is_some_and(|(_, route)| before.needs_login(route))
            };
            let mut paths = typical_paths(before, site).into_iter();
            if let Some(path) = paths.find(|path| is_answered(path) && needed_login(path)) {
                return Some(path);
            }
        }
    }
    None
}

/// Paths that stand for all others: who answers can only change at the paths of routes, below
/// them, and with their endings.
fn typical_paths(one: &ScopedSite<'_>, other: &ScopedSite<'_>) -> BTreeSet<String> {
    let routes = || one.routes.iter().chain(&other.routes).map(|(_, r)| *r);
    let endings: BTreeSet<&str> = routes().filter_map(|r| r.ending.as_deref()).collect();
    let mut paths = BTreeSet::new();
    for route in routes() {
        let below = format!("{}/*", route.path.trim_end_matches('/'));
        paths.extend(endings.iter().map(|ending| format!("{below}{ending}")));
        paths.extend([route.path.clone(), below]);
    }
    paths
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    const OLD: &str = r#"
version = 1
[[upstream]]
name = "open"
servers = ["http://localhost:1"]
[[upstream]]
name = "secret"
servers = ["http://localhost:2", "http://localhost:3"]
[[site]]
hosts = ["a.example", "*.a.example"]
listeners = ["https"]
[[site.route]]
path = "/"
upstream = "open"
[[site.route]]
path = "/besucher/"
login = "auth"
root = "/srv"
[[site.route]]
path = "/api/visits"
login = "auth"
upstream = "open"
[[site]]
hosts = ["b.example"]
listeners = ["https"]
login = "auth"
[[site.route]]
path = "/"
upstream = "secret"
"#;

    const VISITS: &str = r#"[[site.route]]
path = "/api/visits"
login = "auth"
upstream = "open"
"#;

    const NONE: [&str; 0] = [];

    /// The places of the warnings when `new` replaces the configuration above.
    fn warnings(new: &str) -> Vec<String> {
        let warnings = lost_protection(&parse(OLD).unwrap(), &parse(new).unwrap());
        warnings.into_iter().map(|warning| warning.at).collect()
    }

    /// With another site at the end.
    fn with_site(host: &str, path: &str, target: &str) -> String {
        format!(
            "{OLD}[[site]]\nhosts = [\"{host}\"]\nlisteners = [\"https\"]\n\
             [[site.route]]\npath = \"{path}\"\n{target}\n"
        )
    }

    #[test]
    fn only_routes_that_become_open_are_reported() {
        assert_eq!(warnings(OLD), NONE);
        let more = OLD.replacen("path = \"/\"", "path = \"/\"\nlogin = \"auth\"", 1);
        assert_eq!(warnings(&more), NONE);

        // Without the entry, without the whole route, without the login of the site.
        let visits = VISITS.replace("login = \"auth\"\n", "");
        assert_eq!(
            warnings(&OLD.replace(VISITS, &visits)),
            ["site[0].route[2]"]
        );
        assert_eq!(warnings(&OLD.replace(VISITS, "")), ["site[0].route[0]"]);
        let open_site = OLD.replace("login = \"auth\"\n[[", "[[");
        assert_eq!(warnings(&open_site), ["site[1].route[0]"]);

        let part = VISITS
            .replace("/api/visits", "/besucher/x")
            .replace("login = \"auth\"\n", "");
        let with_part = OLD.replace(VISITS, &format!("{VISITS}{part}"));
        assert_eq!(warnings(&with_part), ["site[0].route[3]"]);

        // The wildcard answered for this host until now.
        let host = |path| with_site("x.a.example", path, "upstream = \"open\"");
        assert_eq!(warnings(&host("/")), ["site[2].route[0]"]);
        assert_eq!(warnings(&host("/other")), NONE);
    }

    #[test]
    fn exact_paths_and_endings_can_open_something() {
        let with = |route: &str| OLD.replace(VISITS, &format!("{VISITS}[[site.route]]\n{route}"));
        let open = "upstream = \"open\"\n";
        let program = format!("path = \"/besucher/\"\nending = \".php\"\n{open}");
        assert_eq!(warnings(&with(&program)), ["site[0].route[3]"]);
        let page = format!("path = \"/besucher/a\"\nexact = true\n{open}");
        assert_eq!(warnings(&with(&page)), ["site[0].route[3]"]);
        // The longer route with the login still answers for its part.
        let everywhere = format!("path = \"/\"\nending = \".php\"\n{open}");
        assert_eq!(warnings(&with(&everywhere)), NONE);

        // Only a part of what the login protected keeps it.
        for part in ["exact = true", "ending = \".php\""] {
            let less = VISITS.replace("login", &format!("{part}\nlogin"));
            assert_eq!(
                warnings(&OLD.replace(VISITS, &less)),
                ["site[0].route[0]"],
                "{part}"
            );
        }
    }

    #[test]
    fn another_way_to_a_protected_target_is_reported() {
        const RENAMED: &str = r#"[[upstream]]
name = "new"
servers = ["http://localhost:3", "http://localhost:2"]
"#;
        for (target, is_reported) in [
            ("upstream = \"secret\"", true),
            ("upstream = \"new\"", true),
            ("root = \"/srv/\"", true),
            ("upstream = \"open\"", false),
            ("root = \"/other\"", false),
        ] {
            let new = with_site("c.example", "/", target) + RENAMED;
            assert_eq!(warnings(&new).len(), usize::from(is_reported), "{target}");
        }
    }
}
