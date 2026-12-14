//! What the routes of 3lisx can do, and which requests they answer.

use elisx_config::Route;

pub const ALWAYS_TEMPORARY: &str = "redirects are always temporary (status 307)";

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

/// Whether both paths are the same route.
pub fn is_same(one: &str, other: &str) -> bool {
    trim(one) == trim(other)
}

/// Whether a route for `outer` also answers requests for `inner`.
pub fn contains(outer: &str, inner: &str) -> bool {
    let rest = trim(inner).strip_prefix(trim(outer));
    rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// What a route does differently from a server that compares paths as text.
pub fn difference(path: &str, is_exact: bool) -> Option<String> {
    if is_exact {
        Some(format!("also counts for everything below {path:?}"))
    } else if path.ends_with('/') {
        None
    } else {
        Some(format!(
            "only whole parts of a path count, so not for \"{path}x\""
        ))
    }
}

/// 3lisx would replace what the backend sends in these headers, which can break logins.
pub fn is_only_from_backends(header: &str) -> bool {
    let names = ["link", "set-cookie", "www-authenticate"];
    names.iter().any(|name| name.eq_ignore_ascii_case(header))
}

fn trim(path: &str) -> &str {
    path.trim_end_matches('/')
}
