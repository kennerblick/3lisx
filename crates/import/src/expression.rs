//! Regular expressions, and the paths that some of them mean.

use elisx_config::check_path;
use regex::{Regex, RegexBuilder};

use crate::route::Path;

pub fn expression(text: &str, ignores_case: bool) -> Option<Regex> {
    let mut builder = RegexBuilder::new(text);
    builder.case_insensitive(ignores_case).build().ok()
}

/// `/a` stands for itself and everything below it, but not for `/ab`.
pub fn below(path: &str) -> Option<Path> {
    check_path(path).ok()?;
    Some(match path.ends_with('/') {
        true => Path::Prefix(path.into()),
        false => Path::Below(path.into()),
    })
}

/// A regular expression that only means a path.
#[derive(Debug, PartialEq, Eq)]
pub struct Rule {
    pub path: Path,
    /// What comes before the part of the path that `$1` contains.
    pub before_first: Option<String>,
}

impl Rule {
    /// `None` if it is more complicated than that.
    pub fn read(expression: &str) -> Option<Self> {
        let (is_anchored, rest) = match expression.strip_prefix('^') {
            Some(rest) => (true, rest),
            None => (false, expression),
        };
        // `^(/a/.*)$`
        let whole = rest.strip_suffix('$').unwrap_or(rest);
        let whole = whole
            .strip_prefix("(/")
            .and_then(|whole| whole.strip_suffix(".*)"));
        let (start, rest) = match whole {
            Some(whole) => (Some(String::new()), format!("/{whole}.*")),
            None => (None, rest.to_owned()),
        };
        let (path, end) = literal(&rest);
        let before_first = match end {
            "(.*)" | "(.*)$" => Some(path.clone()),
            "/?(.*)" | "/?(.*)$" => Some(format!("{path}/")),
            _ => start,
        };
        let is_everything = path.is_empty() || path == "/";
        if !is_anchored
            && !(is_everything && (end.contains(".*") || end == ".?"))
            && !rest.is_empty()
        {
            return None;
        }
        let path = match end {
            "" | ".*" | ".*$" | "(.*)" | "(.*)$" => Path::Prefix(path),
            "$" | "/?$" if !path.is_empty() => Path::Exact(path),
            "/?(.*)" | "/?(.*)$" | ".?" if path.is_empty() => Path::everything(),
            _ => return None,
        };
        let path = match path {
            Path::Prefix(path) if path.is_empty() => Path::everything(),
            path => path,
        };
        check_path(path.text()).ok()?;
        Some(Self { path, before_first })
    }
}

/// Splits the fixed text at the beginning from the rest.
pub fn literal(expression: &str) -> (String, &str) {
    let mut text = String::new();
    let mut rest = expression;
    loop {
        let mut characters = rest.chars();
        let (c, after) = match characters.next() {
            Some('\\') => match characters.next() {
                Some(c) if !c.is_alphanumeric() => (c, characters.as_str()),
                _ => return (text, rest),
            },
            Some(c) if !".[](){}+*?|^$".contains(c) => (c, characters.as_str()),
            _ => return (text, rest),
        };
        if after.starts_with(['*', '+', '?', '{']) {
            return (text, rest);
        }
        text.push(c);
        rest = after;
    }
}

#[cfg(test)]
mod tests {
    use super::{Path, Rule};

    #[test]
    fn simple_expressions_are_paths() {
        let prefix = |path: &str| Path::Prefix(path.into());
        let exact = |path: &str| Path::Exact(path.into());
        for (expression, path, before_first) in [
            ("^", prefix("/"), None),
            ("", prefix("/"), None),
            ("^/", prefix("/"), None),
            (".*", prefix("/"), None),
            (".?", prefix("/"), None),
            ("(.*)", prefix("/"), Some("")),
            ("^(.*)$", prefix("/"), Some("")),
            ("^/(.*)$", prefix("/"), Some("/")),
            ("^/?(.*)$", prefix("/"), Some("/")),
            ("^/a/(.*)$", prefix("/a/"), Some("/a/")),
            ("^(/a/.*)$", prefix("/a/"), Some("")),
            (r"^/a\.b", prefix("/a.b"), None),
            ("^/a$", exact("/a"), None),
            ("^/a/?$", exact("/a"), None),
        ] {
            let before_first = before_first.map(str::to_owned);
            let expected = Rule { path, before_first };
            assert_eq!(Rule::read(expression), Some(expected), "{expression}");
        }
        for expression in [
            "/a",
            "a$",
            "^/a.b",
            "^/(a|b)",
            "^/a+",
            "^/a?",
            "^/ab?$",
            r"\.php$",
            r"^/\d",
            "^a",
            "^/[ab]",
            "$",
            "^$",
            "^(/a|/b/.*)$",
            "^/a/?(.*)$",
            "^((/a).*)$",
            "^/a{2}",
        ] {
            assert_eq!(Rule::read(expression), None, "{expression}");
        }
    }
}
