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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Path {
    Exact(String),
    /// Compared as text, so `/a` also stands for `/ab`.
    Prefix(String),
}

impl Path {
    pub fn everything() -> Self {
        Self::Prefix("/".into())
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Exact(path) | Self::Prefix(path) => path,
        }
    }

    /// Whether every request for `other` fits here, too.
    pub fn contains(&self, other: &Self) -> bool {
        match self {
            Self::Exact(_) => self == other,
            Self::Prefix(path) => other.text().starts_with(path),
        }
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

/// What happens to a header that the backend should get, or why this is not possible.
pub fn backend_header(name: &str) -> Result<&'static str, &'static str> {
    match name.to_ascii_lowercase().as_str() {
        "x-forwarded-for" | "x-forwarded-proto" | "x-forwarded-host" => {
            Ok("3lisx sets this header itself, from the connection of the visitor")
        }
        "forwarded" | "x-forwarded-port" | "x-forwarded-prefix" | "x-real-ip" => {
            Ok("the backend does not get this header")
        }
        _ => Err(
            "the backend would not get this header from 3lisx, but could get a forged one from \
             visitors",
        ),
    }
}

/// Braces mean something else in 3lisx.
pub fn literal(text: &str) -> Result<&str, &'static str> {
    match text.contains(['{', '}']) {
        true => Err("braces are not possible in the target"),
        false => Ok(text),
    }
}

fn trim(path: &str) -> &str {
    path.trim_end_matches('/')
}
