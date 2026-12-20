//! Which route answers a path (ADR-0038). Everything that needs to know this asks here, so
//! that the check never expects something else than the server does.

use std::cmp::Reverse;

use crate::Route;

/// Of paths with routes. More would keep a check busy for seconds.
pub const MOST_COMPARISONS: usize = 50_000_000;

/// The paths for which a route is meant.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Scope {
    /// Without the slash at the end, except for `Exact`.
    path: String,
    kind: Kind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Kind {
    /// The path and everything below it.
    Below,
    /// Of these, only paths with a segment that ends like this.
    Ending(String),
    Exact,
}

/// How well a route fits. The greatest wins: first the longest path, then the kind.
type Fit = (usize, Rank);

#[derive(PartialEq, Eq, PartialOrd, Ord)]
enum Rank {
    Below,
    /// The number of the segment. An earlier one is greater.
    Ending(Reverse<usize>),
    Exact,
}

impl Scope {
    pub fn of(route: &Route) -> Self {
        let trimmed = route.path.trim_end_matches('/');
        let (path, kind) = match &route.ending {
            _ if route.exact => (route.path.as_str(), Kind::Exact),
            Some(ending) => (trimmed, Kind::Ending(ending.clone())),
            None => (trimmed, Kind::Below),
        };
        Self {
            path: path.into(),
            kind,
        }
    }

    /// The same for paths that `folded` returns.
    pub fn folded(&self) -> Self {
        let path = folded(self.path.as_bytes());
        Self {
            path: path.unwrap_or_else(|| self.path.clone()),
            kind: self.kind.clone(),
        }
    }

    fn fit(&self, path: &[u8]) -> Option<Fit> {
        let rank = match &self.kind {
            Kind::Exact => (path == self.path.as_bytes()).then_some(Rank::Exact)?,
            _ if !self.contains(path) => return None,
            Kind::Below => Rank::Below,
            Kind::Ending(ending) => {
                let mut segments = path.split(|b| *b == b'/');
                let first = segments.position(|segment| ends_with(segment, ending))?;
                Rank::Ending(Reverse(first))
            }
        };
        Some((self.path.trim_end_matches('/').len(), rank))
    }

    fn contains(&self, path: &[u8]) -> bool {
        let rest = path.strip_prefix(self.path.as_bytes());
        rest.is_some_and(|rest| rest.is_empty() || rest[0] == b'/')
    }
}

/// A decoded path as the most tolerant backend could read it: without upper case, other
/// characters in place of a slash, or dots and spaces at the end of a name, which Windows leaves
/// out. Two paths that are the same for any of these backends are the same here. `None` if this
/// leads to a segment that means another directory.
pub fn folded(path: &[u8]) -> Option<String> {
    let text: String = String::from_utf8_lossy(path)
        .chars()
        .map(usual)
        .flat_map(char::to_lowercase)
        .collect();
    let mut folded = String::new();
    for segment in text.split('/') {
        let name = segment.trim();
        if matches!(name, "." | "..") {
            return None;
        }
        let name = name.trim_end_matches(|c: char| c == '.' || c.is_whitespace());
        if !name.is_empty() {
            folded.push('/');
            folded.push_str(name);
        }
    }
    Some(folded)
}

/// What some systems make of a character that looks like another one ("best fit").
fn usual(character: char) -> char {
    let wide = u32::from(character).wrapping_sub(0xfee0);
    let character = match u8::try_from(wide) {
        Ok(wide @ b'!'..=b'~') => char::from(wide),
        _ => character,
    };
    match character {
        // `RoutePath` uses zero for an encoded slash.
        '\0' | '\\' | '\u{2044}' | '\u{2215}' | '\u{2216}' | '\u{29f5}' | '\u{29f8}'
        | '\u{29f9}' | '\u{fe68}' => '/',
        '\u{2024}' | '\u{fe52}' => '.',
        _ => character,
    }
}

/// The route that answers `path`, which is decoded and has no repeated slashes.
pub fn find_route<'a, T>(
    routes: &'a [T],
    scope: impl Fn(&T) -> &Scope,
    path: &[u8],
) -> Option<&'a T> {
    let fitting = routes
        .iter()
        .filter_map(|route| Some((scope(route).fit(path)?, route)));
    let best = fitting.max_by(|(one, _), (other, _)| one.cmp(other));
    best.map(|(_, route)| route)
}

/// Upper and lower case are the same, because some backends do not distinguish them.
fn ends_with(segment: &[u8], ending: &str) -> bool {
    let start = segment.len().checked_sub(ending.len());
    start.is_some_and(|start| segment[start..].eq_ignore_ascii_case(ending.as_bytes()))
}

/// Whether a file may contain the source code of a program: PHP, or one of the endings that
/// `Config::program_endings` returns.
pub fn is_program(name: &str, endings: &[String]) -> bool {
    is_php(name) || endings.iter().any(|ending| has_ending(name, ending))
}

/// Whether a file could show the source code of a PHP program, such as `a.php` or a copy like
/// `a.php.bak` and `a.PHP~`.
pub fn is_php(name: &str) -> bool {
    parts_after_dots(name).any(|part| {
        let part = part.to_ascii_lowercase();
        let version = part.strip_prefix("php");
        version.is_some_and(|rest| rest.bytes().all(|b| b.is_ascii_digit()))
            || ["phtml", "pht", "phar", "phps"].contains(&part.as_str())
    })
}

/// Whether a file has this ending or is a copy of one that has it.
fn has_ending(name: &str, ending: &str) -> bool {
    let wanted = ending.trim_start_matches('.');
    parts_after_dots(name).any(|part| part.eq_ignore_ascii_case(wanted))
}

/// `php` and `bak` in `a-b.php~.bak`.
fn parts_after_dots(name: &str) -> impl Iterator<Item = &str> {
    name.split('.').skip(1).map(|part| {
        let end = part.find(|c: char| !c.is_ascii_alphanumeric());
        &part[..end.unwrap_or(part.len())]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parse;

    /// One route for each path. `=` at the beginning stands for `exact`, `*.x` at the end for an
    /// ending.
    fn answering<'a>(routes: &[&'a str], path: &str) -> Option<&'a str> {
        let routes: Vec<(&str, Scope)> = routes.iter().map(|text| (*text, scope(text))).collect();
        find_route(&routes, |(_, scope)| scope, path.as_bytes()).map(|(text, _)| *text)
    }

    fn scope(text: &str) -> Scope {
        let exact = text.starts_with('=');
        let (path, ending) = match text.trim_start_matches('=').split_once('*') {
            Some((path, ending)) => (path, format!("ending = {ending:?}")),
            None => (text.trim_start_matches('='), String::new()),
        };
        let config = format!(
            "version = 1\n[[site]]\nhosts = []\nlisteners = []\n\
             [[site.route]]\npath = {path:?}\nexact = {exact}\n{ending}"
        );
        Scope::of(&parse(&config).unwrap().sites[0].routes[0])
    }

    #[test]
    fn longest_path_then_exact_then_ending() {
        const ROUTES: [&str; 8] = [
            "/",
            "/*.php",
            "=/lernen/index.php",
            "/portsentry/*.php",
            "/admin/",
            "=/admin/open",
            "/*.cgi",
            "=/",
        ];
        let mut reversed = ROUTES;
        reversed.reverse();
        for (path, expected) in [
            ("/", "=/"),
            ("/a", "/"),
            ("/wp-login.php", "/*.php"),
            ("/a/b/X.PhP", "/*.php"),
            ("/x.php/y", "/*.php"),
            ("/x.php/", "/*.php"),
            ("/x.php/y.cgi", "/*.php"),
            ("/x.cgi/y.php", "/*.cgi"),
            ("/.php", "/*.php"),
            ("/x.phpx", "/"),
            ("/xphp", "/"),
            ("/x.php.bak", "/"),
            ("/lernen/index.php", "=/lernen/index.php"),
            // Only exactly this path.
            ("/lernen/index.php/", "/*.php"),
            ("/lernen/index.php/x", "/*.php"),
            ("/lernen/INDEX.php", "/*.php"),
            ("/portsentry/a.php", "/portsentry/*.php"),
            ("/portsentry/a", "/"),
            ("/portsentryx/a.php", "/*.php"),
            // An ending for the whole site does not lead around the login of a part.
            ("/admin/a.php", "/admin/"),
            ("/admin", "/admin/"),
            ("/admin/open", "=/admin/open"),
            ("/admin/open/x", "/admin/"),
        ] {
            assert_eq!(answering(&ROUTES, path), Some(expected), "{path}");
            assert_eq!(answering(&reversed, path), Some(expected), "{path}");
        }
        assert_eq!(answering(&["/*.php"], "/a"), None);
        assert_eq!(answering(&["=/a/"], "/a"), None);
        assert_eq!(answering(&["/a/*.php"], "/b.php"), None);
    }

    #[test]
    fn tolerant_readings_are_the_same() {
        for path in [
            "/admin/x",
            "/Admin/X",
            "/admin./x",
            "/admin /x. .",
            "/admin//x/",
            "/admin\0x",
            "/admin\\x",
            "/admin／x",
            "/ａdmin∕x",
            "/... /admin/x",
        ] {
            assert_eq!(
                folded(path.as_bytes()).as_deref(),
                Some("/admin/x"),
                "{path}"
            );
        }
        assert_eq!(folded("/\u{212a}im".as_bytes()).as_deref(), Some("/kim"));
        assert_eq!(folded(b"/").as_deref(), Some(""));
        for path in ["/a/.. /b", "/a/．．/b", "/a/. /b", "/a／..／b"] {
            assert_eq!(folded(path.as_bytes()), None, "{path}");
        }
        for path in ["/admin.x", "/.admin", "/ad min", "/admin-x"] {
            assert_eq!(folded(path.as_bytes()).as_deref(), Some(path));
        }
    }

    #[test]
    fn source_code_is_recognised() {
        for name in [
            "a.php",
            "a.PHP",
            "a.php5",
            "a.phtml",
            "a.phar",
            "a.phps",
            "config.php.bak",
            "config.php~",
            "config.php_old",
            "a.php.gz",
            ".a.php.swp",
            "a.php ",
            "a.php;x",
        ] {
            assert!(is_php(name), "{name}");
        }
        for name in ["php", "php.txt", "a-php.html", "a.phpx", "a.graphql", "a"] {
            assert!(!is_php(name), "{name}");
        }
        assert!(has_ending("a.CGI~", ".cgi"));
        assert!(!has_ending("cgi.txt", ".cgi"));
    }
}
