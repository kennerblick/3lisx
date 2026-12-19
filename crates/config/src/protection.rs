use std::collections::{BTreeSet, HashMap, HashSet};

use crate::{Config, HostMap, MOST_COMPARISONS, Problem, Route, Scope, Severity, Site, find_route};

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
    let mut comparisons_left = MOST_COMPARISONS;
    for (i, site) in scoped(new).iter().enumerate() {
        let opened = opened_paths(old, site, &mut comparisons_left);
        if opened.is_none() {
            warnings.push(Problem {
                severity: Severity::Warning,
                at: format!("site[{i}]"),
                message: "has too many routes to find those that lose their login".into(),
            });
        }
        let opened = opened.unwrap_or_default();
        for (j, (_, route)) in site.routes.iter().enumerate() {
            if site.needs_login(route) {
                continue;
            }
            let message = if let Some(path) = opened.get(&j) {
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

    /// The index of the route.
    fn answering(&self, path: &str) -> Option<usize> {
        let (_, route) = find_route(&self.routes, |(scope, _)| scope, path.as_bytes())?;
        self.routes
            .iter()
            .position(|(_, r)| std::ptr::eq(*r, *route))
    }

    fn protects(&self, path: &str) -> bool {
        let route = self.answering(path).map(|i| self.routes[i].1);
        route.is_some_and(|route| self.needs_login(route))
    }
}

fn scoped(config: &Config) -> Vec<ScopedSite<'_>> {
    let sites = config.sites.iter().map(|site| ScopedSite {
        site,
        routes: site.routes.iter().map(|r| (Scope::of(r), r)).collect(),
    });
    sites.collect()
}

/// For the routes of `site`, by index: a path that the route answers and that needed a login
/// for one of its hosts. `None` if finding them takes too long.
fn opened_paths(
    old: &[ScopedSite<'_>],
    site: &ScopedSite<'_>,
    comparisons_left: &mut usize,
) -> Option<HashMap<usize, String>> {
    let mut opened = HashMap::new();
    let with_login = |site: &&ScopedSite<'_>| site.routes.iter().any(|(_, r)| site.needs_login(r));
    for before in predecessors(old, site).into_iter().filter(with_login) {
        let routes = before.routes.len() + site.routes.len();
        let paths = (endings(before, site).len() + 2).saturating_mul(routes);
        *comparisons_left = comparisons_left.checked_sub(paths.saturating_mul(routes))?;
        for path in typical_paths(before, site) {
            if before.protects(&path)
                && let Some(index) = site.answering(&path)
            {
                opened.entry(index).or_insert(path);
            }
        }
    }
    Some(opened)
}

/// The sites that answered until now for the hosts of `site`.
fn predecessors<'a>(old: &'a [ScopedSite<'a>], site: &ScopedSite<'_>) -> Vec<&'a ScopedSite<'a>> {
    let mut found: Vec<&ScopedSite<'_>> = Vec::new();
    for listener in site.site.listeners.iter().collect::<BTreeSet<_>>() {
        let sites = old.iter().filter(|s| s.site.listeners.contains(listener));
        let sites: HostMap<&ScopedSite<'_>> = sites
            .flat_map(|site| site.site.hosts.iter().map(move |host| (host.clone(), site)))
            .collect();
        for before in site.site.hosts.iter().filter_map(|host| sites.get(host)) {
            if !found.iter().any(|known| std::ptr::eq(*known, *before)) {
                found.push(before);
            }
        }
    }
    found
}

fn endings<'a>(one: &ScopedSite<'a>, other: &ScopedSite<'a>) -> BTreeSet<&'a str> {
    let routes = one.routes.iter().chain(&other.routes);
    routes.filter_map(|(_, r)| r.ending.as_deref()).collect()
}

/// Paths that stand for all others: who answers can only change at the paths of routes, below
/// them, and with their endings.
fn typical_paths(one: &ScopedSite<'_>, other: &ScopedSite<'_>) -> BTreeSet<String> {
    let endings = endings(one, other);
    let mut paths = BTreeSet::new();
    for (_, route) in one.routes.iter().chain(&other.routes) {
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

    /// People who may only look can ask for this comparison.
    #[test]
    fn many_routes_do_not_take_long() {
        let with = |number: usize, entry: &dyn Fn(usize) -> String| {
            let routes: String = (0..number)
                .map(|i| {
                    format!(
                        "[[site.route]]\npath = \"/{i}\"\nupstream = \"open\"\n{}",
                        entry(i)
                    )
                })
                .collect();
            OLD.replace(VISITS, &format!("{VISITS}{routes}"))
        };
        let start = std::time::Instant::now();
        let listeners = format!("listeners = [{}]", "\"https\",".repeat(1000));
        let repeated = OLD.replacen("listeners = [\"https\"]", &listeners, 1);
        assert_eq!(warnings(&repeated), NONE);
        assert_eq!(warnings(&with(1000, &|_| String::new())), NONE);
        let endings = with(1000, &|i| format!("ending = \".{i}\"\n"));
        assert_eq!(warnings(&endings), ["site[0]"], "says that it gave up");
        let open = endings.replace("login = \"auth\"\n", "");
        let (open, config) = (parse(&open).unwrap(), parse(&endings).unwrap());
        assert_eq!(lost_protection(&open, &config), [], "nothing to lose");
        assert!(start.elapsed().as_secs() < 20, "{:?}", start.elapsed());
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
