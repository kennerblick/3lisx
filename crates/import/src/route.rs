//! What the routes of 3lisx can do, and which requests they answer.

use elisx_config::Route;

pub const ALWAYS_TEMPORARY: &str = "redirects are always temporary (status 307)";
pub const COMPRESSION: &str =
    "only text files are compressed, answers of backends only with compress_backend = true";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Upstream(String),
    /// Runs scripts below `root`.
    Script {
        upstream: String,
        root: String,
    },
    Root(String),
    Redirect(String),
    /// Only for those whom the login with this name lets pass.
    Protected(Box<Self>, String),
}

impl Action {
    pub fn protected_by(self, login: Option<String>) -> Self {
        match login {
            Some(login) => Self::Protected(Box::new(self), login),
            None => self,
        }
    }

    pub fn login(&self) -> Option<&str> {
        match self {
            Self::Protected(_, login) => Some(login),
            _ => None,
        }
    }

    /// Whether a backend gets the whole request.
    pub fn forwards(&self) -> bool {
        match self {
            Self::Protected(action, _) => action.forwards(),
            Self::Upstream(_) => true,
            Self::Script { .. } | Self::Root(_) | Self::Redirect(_) => false,
        }
    }

    pub fn route(&self, path: String) -> Route {
        let mut route = Route {
            path,
            exact: false,
            ending: None,
            login: None,
            public: false,
            limit: None,
            min_client_rate: None,
            idle_seconds: None,
            upstream: None,
            root: None,
            index: None,
            script_root: None,
            redirect: None,
        };
        match self {
            Self::Upstream(name) => route.upstream = Some(name.clone()),
            Self::Script { upstream, root } => {
                route.upstream = Some(upstream.clone());
                route.script_root = Some(root.clone());
            }
            Self::Root(directory) => route.root = Some(directory.clone()),
            Self::Redirect(target) => route.redirect = Some(target.clone()),
            Self::Protected(action, login) => {
                route = action.route(route.path);
                route.login = Some(login.clone());
            }
        }
        route
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Path {
    Exact(String),
    /// Compared as text, so `/a` also stands for `/ab`.
    Prefix(String),
    /// `/a` and `/a/b`, but not `/ab`. This is what 3lisx does.
    Below(String),
}

impl Path {
    pub fn everything() -> Self {
        Self::Prefix("/".into())
    }

    pub fn text(&self) -> &str {
        match self {
            Self::Exact(path) | Self::Prefix(path) | Self::Below(path) => path,
        }
    }

    /// The requests that fit both.
    pub fn and<'a>(&'a self, other: &'a Self) -> Option<&'a Self> {
        match (self, other) {
            (one, other) if other.contains(one) => Some(one),
            (one, other) if one.contains(other) => Some(other),
            _ => None,
        }
    }

    /// Whether every request for `other` fits here, too.
    pub fn contains(&self, other: &Self) -> bool {
        match self {
            Self::Exact(_) => self == other,
            Self::Prefix(path) => other.text().starts_with(path),
            // As text, `/a` also stands for `/ab`.
            Self::Below(path) if matches!(other, Self::Prefix(_)) => {
                let rest = other.text().strip_prefix(path.as_str());
                rest.is_some_and(|rest| rest.starts_with('/'))
            }
            Self::Below(path) => contains(path, other.text()),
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
pub fn difference(path: &Path) -> Option<String> {
    match path {
        Path::Exact(path) => Some(format!("also counts for everything below {path:?}")),
        Path::Prefix(path) if !path.ends_with('/') => Some(format!(
            "only whole parts of a path count, so not for \"{path}x\""
        )),
        Path::Prefix(path) if path != "/" => {
            Some(format!("also counts for {:?}", path.trim_end_matches('/')))
        }
        Path::Prefix(_) | Path::Below(_) => None,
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
        "x-forwarded-for" | "x-forwarded-proto" | "x-forwarded-host" | "x-real-ip" => {
            Ok("3lisx sets this header itself, from the connection of the visitor")
        }
        "forwarded" | "x-forwarded-port" | "x-forwarded-prefix" => {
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

/// Adds scheme and host if the target is only a path.
pub fn complete(target: &str, scheme: &str, has_usual_port: bool) -> Result<String, &'static str> {
    if target.starts_with("http://") || target.starts_with("https://") {
        return Ok(target.into());
    }
    match target.starts_with('/') && has_usual_port {
        true => Ok(format!("{scheme}://{{host}}{target}")),
        false => Err("only a complete address is possible as the target"),
    }
}

fn trim(path: &str) -> &str {
    path.trim_end_matches('/')
}
