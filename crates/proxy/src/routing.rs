use std::{sync::Arc, time::Duration};

use elisx_config::{Scope, find_route, folded};
use hyper::{
    Request,
    header::{HOST, HeaderName},
    http::uri::Authority,
};

use crate::{
    backend::Upstream, cache::Cache, files::Files, headers::HeaderRules, login::Login,
    pace::MinRate, scripts::Scripts, throttle::Throttle,
};

pub enum Action {
    Forward(Arc<Upstream>),
    Redirect(String),
    Serve(Files),
    Run(Scripts),
}

/// What a route promised when it was asked. An open WebSocket connection ends when this
/// changes, for example because the route needs a login now.
#[derive(Clone, PartialEq, Default)]
pub struct Terms {
    route: Option<elisx_config::Route>,
    login: Option<elisx_config::Login>,
    upstream: Option<elisx_config::Upstream>,
}

impl Terms {
    pub fn of(
        config: &elisx_config::Config,
        site: &elisx_config::Site,
        route: &elisx_config::Route,
    ) -> Self {
        let login = site.login_of(route);
        let upstream = route.upstream.as_deref();
        let mut logins = config.logins.iter();
        let mut upstreams = config.upstreams.iter();
        Self {
            route: Some(route.clone()),
            login: logins.find(|l| Some(l.name.as_str()) == login).cloned(),
            upstream: upstreams
                .find(|u| Some(u.name.as_str()) == upstream)
                .cloned(),
        }
    }
}

pub struct Route {
    pub terms: Terms,
    pub scope: Scope,
    /// In addition to the one of the site.
    pub throttle: Option<Throttle>,
    pub min_rate: MinRate,
    /// How long the backend may be silent within an answer, if longer than usual.
    pub idle: Duration,
    /// Without it, the route is open to everybody.
    pub login: Option<Arc<Login>>,
    pub action: Action,
}

impl Route {
    /// Equal for routes with the same login.
    fn login_id(&self) -> Option<*const Login> {
        self.login.as_ref().map(Arc::as_ptr)
    }
}

pub struct Site {
    /// In the configuration.
    pub index: usize,
    /// The first host.
    pub name: String,
    pub log_query: bool,
    pub throttle: Option<Throttle>,
    /// The headers of all logins. A backend may be reachable through several sites, so no
    /// site accepts them from clients.
    pub identity: Arc<[HeaderName]>,
    pub max_body: u64,
    pub compress_backend: bool,
    /// Shared by all sites that use it.
    pub cache: Option<Arc<Cache>>,
    pub headers: HeaderRules,
    pub routes: Routes,
}

pub struct Routes {
    routes: Vec<Route>,
    /// The scopes as the most tolerant backend reads them, with the index of their route. Empty
    /// if it makes no difference for a login which route answers.
    folded: Vec<(Scope, usize)>,
}

impl Routes {
    pub fn new(routes: Vec<Route>) -> Self {
        let mut logins = routes.iter().map(Route::login_id);
        let first = logins.next();
        let folded = match logins.any(|login| Some(login) != first) {
            true => (0..)
                .zip(&routes)
                .map(|(i, r)| (r.scope.folded(), i))
                .collect(),
            false => Vec::new(),
        };
        Self { routes, folded }
    }

    pub fn find(&self, path: &RoutePath) -> Option<&Route> {
        find_route(&self.routes, |route| &route.scope, &path.0)
    }

    /// Whether a backend could take the path for one that needs another login than `route`, for
    /// example because it does not distinguish upper and lower case (ADR-0055).
    pub fn evades_login(&self, path: &RoutePath, route: &Route) -> bool {
        if self.folded.is_empty() {
            return false;
        }
        let Some(path) = folded(&path.0) else {
            return true;
        };
        let found = find_route(&self.folded, |(scope, _)| scope, path.as_bytes());
        let other = found.and_then(|(_, index)| self.routes.get(*index));
        other.is_some_and(|other| other.login.is_some() && other.login_id() != route.login_id())
    }
}

/// The host a request is meant for. `None` if it is missing or ambiguous.
pub fn requested_authority<B>(request: &Request<B>) -> Option<Authority> {
    let mut headers = request.headers().get_all(HOST).iter();
    let header = match (headers.next(), headers.next()) {
        (_, Some(_)) => return None,
        (Some(value), None) => Some(Authority::try_from(value.as_bytes()).ok()?),
        (None, None) => None,
    };
    let target = request.uri().authority();
    if let (Some(target), Some(header)) = (target, &header)
        && target != header
    {
        return None;
    }
    let authority = target.cloned().or(header)?;
    is_plain(&authority).then_some(authority)
}

/// Backends use the port in links, so a client may only name the one that it has really reached
/// (ADR-0051). The usual one is left out.
pub fn with_real_port(authority: Authority, scheme: &str, listener: u16) -> Option<Authority> {
    let usual = if scheme == "https" { 443 } else { 80 };
    match authority.port_u16() {
        None => Some(authority),
        Some(port) if port == usual => authority.host().parse().ok(),
        Some(port) if port == listener => format!("{}:{port}", authority.host()).parse().ok(),
        Some(_) => None,
    }
}

/// Only a name or IP address with an optional port. Everything else would reach
/// backends and redirects unchecked.
fn is_plain(authority: &Authority) -> bool {
    let host = authority.host();
    let host_ok = host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b"-_.:[]".contains(&b));
    let port_ok = match authority.as_str().strip_prefix(host) {
        Some("") => true,
        Some(rest) => rest.strip_prefix(':').is_some_and(is_port),
        None => false,
    };
    host_ok && port_ok
}

fn is_port(text: &str) -> bool {
    text.bytes().all(|b| b.is_ascii_digit()) && text.parse::<u16>().is_ok()
}

/// Stands for an encoded slash, which must not separate segments. Real zero
/// bytes are refused.
const ENCODED_SLASH: u8 = 0;

/// A request path in the form that routes are compared with: decoded and without
/// repeated slashes.
#[derive(Debug, Clone, PartialEq)]
pub struct RoutePath(Vec<u8>);

impl RoutePath {
    /// `None` for paths that a backend might read differently than 3lisx.
    pub fn parse(raw: &str) -> Option<Self> {
        if !raw.starts_with('/') {
            return None;
        }
        let mut path = decode(raw.as_bytes())?;
        if path.split(is_separator).any(is_dot_segment) {
            return None;
        }
        path.dedup_by(|a, b| *a == b'/' && *b == b'/');
        Some(Self(path))
    }

    /// The path of a file in this directory.
    pub fn with_file(&self, name: &str) -> Self {
        Self([&self.0, name.as_bytes()].concat())
    }

    /// Whether every backend reads the same path as 3lisx. Some take an encoded slash, a
    /// backslash or a semicolon for a separator, or decode twice. Such a request could belong
    /// to a route with a login, although it was found to belong to an open one.
    pub fn is_unambiguous(&self) -> bool {
        let is_encoded =
            |part: &[u8]| part[0] == b'%' && part[1..].iter().all(u8::is_ascii_hexdigit);
        !self
            .0
            .iter()
            .any(|b| matches!(*b, b'\\' | b';' | ENCODED_SLASH))
            && !self.0.windows(3).any(is_encoded)
            && !self.0.windows(2).any(is_overlong)
    }

    /// `None` if it contains encoded slashes or is not UTF-8.
    pub fn as_text(&self) -> Option<&str> {
        let text = std::str::from_utf8(&self.0).ok()?;
        (!self.0.contains(&ENCODED_SLASH)).then_some(text)
    }
}

fn decode(raw: &[u8]) -> Option<Vec<u8>> {
    let mut decoded = Vec::with_capacity(raw.len());
    let mut bytes = raw.iter();
    while let Some(&byte) = bytes.next() {
        if byte != b'%' {
            decoded.push(byte);
            continue;
        }
        let byte = hex(*bytes.next()?)? << 4 | hex(*bytes.next()?)?;
        match byte {
            b'/' => decoded.push(ENCODED_SLASH),
            _ if byte.is_ascii_control() => return None,
            _ => decoded.push(byte),
        }
    }
    Some(decoded)
}

/// The beginning of a character in more bytes than UTF-8 allows. Some old decoders read
/// `%c0%af` as a slash.
fn is_overlong(bytes: &[u8]) -> bool {
    matches!(
        bytes,
        [0xc0 | 0xc1, 0x80..=0xbf] | [0xe0, 0x80..=0x9f] | [0xf0, 0x80..=0x8f]
    )
}

fn hex(digit: u8) -> Option<u8> {
    char::from(digit)
        .to_digit(16)
        .and_then(|value| u8::try_from(value).ok())
}

fn is_separator(byte: &u8) -> bool {
    matches!(*byte, b'/' | b'\\' | ENCODED_SLASH)
}

/// Some backends cut off everything after a semicolon, so `..;x` counts too.
fn is_dot_segment(segment: &[u8]) -> bool {
    let name = segment.split(|b| *b == b';').next().unwrap_or_default();
    name == b"." || name == b".."
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matched(path: &str) -> Option<String> {
        let config = elisx_config::parse(
            r#"
version = 1
[[site]]
hosts = []
listeners = []
route = [
    { path = "/" },
    { path = "/app" },
    { path = "/app/admin" },
    { path = "/", ending = ".php" },
    { path = "/app/real.php", exact = true },
]
"#,
        );
        let config = config.unwrap();
        let routes = config.sites[0].routes.iter().map(|route| {
            let action = Action::Redirect(route.title());
            Route {
                terms: Terms::default(),
                scope: Scope::of(route),
                throttle: None,
                min_rate: MinRate::default(),
                idle: Duration::ZERO,
                login: None,
                action,
            }
        });
        let routes = Routes::new(routes.collect());
        match &routes.find(&RoutePath::parse(path)?)?.action {
            Action::Redirect(prefix) => Some(prefix.clone()),
            _ => None,
        }
    }

    #[test]
    fn longest_prefix_wins_on_whole_segments() {
        for (path, expected) in [
            ("/", "/"),
            ("/apple", "/"),
            ("/app", "/app"),
            ("/app/", "/app"),
            ("/app/x", "/app"),
            ("/app/admin/x", "/app/admin"),
        ] {
            assert_eq!(matched(path).as_deref(), Some(expected), "{path}");
        }
    }

    #[test]
    fn disguised_paths_reach_the_same_route() {
        for path in ["/%61pp/admin", "//app//admin", "/app/%61dmin/"] {
            assert_eq!(matched(path).as_deref(), Some("/app/admin"), "{path}");
        }
        assert_eq!(matched("/app%2Fadmin").as_deref(), Some("/"));
        for path in ["/x.php", "/x.%70hp", "/x%2Ephp", "//x.PHP", "/x.php/%61"] {
            assert_eq!(matched(path).as_deref(), Some("/*.php"), "{path}");
        }
        for path in ["/app/real.php", "/app//re%61l.php"] {
            assert_eq!(
                matched(path).as_deref(),
                Some("/app/real.php (exact)"),
                "{path}"
            );
        }
        assert_eq!(matched("/app/real.php/x").as_deref(), Some("/app"));
    }

    #[test]
    fn ambiguous_paths_are_refused() {
        for path in [
            "*",
            "/a/../b",
            "/a/..",
            "/./a",
            "/a/%2e%2E/b",
            // CVE-2021-41773 and CVE-2021-42013 (Apache)
            "/cgi-bin/.%2e/.%2e/etc/passwd",
            "/icons/%%32%65%%32%65/etc/passwd",
            "/a/..%2fb",
            "/a\\..\\b",
            "/a/..;x/b",
            "/a%00",
            "/a%0d%0a",
            "/a%",
            "/a%2",
            "/a%zz",
        ] {
            assert_eq!(RoutePath::parse(path), None, "{path}");
        }
        assert!(RoutePath::parse("/a/...").is_some());
    }

    #[test]
    fn backends_could_read_these_paths_differently() {
        for path in [
            "/a%2fb",
            "/a%2Fb",
            "/a\\b",
            "/a%5cb",
            "/a%5Cb",
            "/a;/b",
            "/a%3bb",
            "/a%252fb",
            "/a%255cb",
            "/a%253bb",
            "/a%25252fb",
            "/%2561",
            "/a/%252e%252e/b",
            "/a%c0%afb",
            "/%c1%a1",
            "/a%e0%80%afb",
            "/a%f0%80%80%afb",
        ] {
            assert!(!RoutePath::parse(path).unwrap().is_unambiguous(), "{path}");
        }
        for path in [
            "/",
            "/a//b",
            "/%61%20b",
            "/100%25",
            "/%25x",
            "/a:b,c=d@e",
            "/%c3%a4",
            "/%e0%a4%85",
            "/%f0%9f%98%80",
            // Latin-1 instead of UTF-8
            "/caf%e9",
            "/%c0propos",
        ] {
            assert!(RoutePath::parse(path).unwrap().is_unambiguous(), "{path}");
        }
    }

    #[test]
    fn host_must_be_unambiguous() {
        let host = |target: &str, headers: &[&str]| {
            let mut request = Request::builder().uri(target);
            for value in headers {
                request = request.header(HOST, *value);
            }
            let authority = requested_authority(&request.body(()).unwrap())?;
            Some(authority.to_string())
        };
        assert_eq!(host("/", &["a.com:8443"]).as_deref(), Some("a.com:8443"));
        assert_eq!(host("https://a.com/", &[]).as_deref(), Some("a.com"));
        assert_eq!(host("http://a.com/", &["a.com"]).as_deref(), Some("a.com"));
        assert_eq!(host("/", &[]), None);
        assert_eq!(host("/", &["a.com", "b.com"]), None);
        assert_eq!(host("http://a.com/", &["b.com"]), None);
        assert_eq!(host("/", &["[::1]:80"]).as_deref(), Some("[::1]:80"));
        for bad in [
            "user@a.com",
            "a.com:80@a.com",
            "a.com/x",
            "a.com:x",
            "a.com:+80",
            "a.com:99999",
            "a'b.com",
            "a%2eb.com",
        ] {
            assert_eq!(host("/", &[bad]), None, "{bad}");
        }
    }
}
