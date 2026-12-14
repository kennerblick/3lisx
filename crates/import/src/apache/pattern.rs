//! What sections and rules apply to: paths, patterns with stars, and regular expressions.

use std::path::Path as FilePath;

use elisx_config::check_path;
use glob::MatchOptions;
use regex::{Regex, RegexBuilder};

use crate::{directive::Directive, route::Path};

const STARS: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: false,
};

#[derive(Debug, Clone)]
pub enum Pattern {
    Text(String),
    Stars(glob::Pattern),
    Expression(Regex),
    /// 3lisx does not understand it, so it could fit anywhere.
    Unknown,
}

impl Pattern {
    /// That of a section, such as `<Files *.txt>` or `<FilesMatch \.txt$>`.
    pub fn of_section(section: &Directive) -> Self {
        let (is_expression, text) = match &section.arguments[..] {
            [tilde, text] if tilde == "~" => (true, text),
            [text] => (section.name.ends_with("match>"), text),
            _ => return Self::Unknown,
        };
        let is_above = section.name.starts_with("<directory") && text.contains("..");
        if text.contains("${") || is_above {
            Self::Unknown
        } else if is_expression {
            expression(text, false).map_or(Self::Unknown, Self::Expression)
        } else if text.contains(['*', '?', '[']) {
            glob::Pattern::new(text).map_or(Self::Unknown, Self::Stars)
        } else {
            Self::Text(text.clone())
        }
    }

    pub fn fits_name(&self, name: &str) -> bool {
        match self {
            Self::Text(text) => text == name,
            Self::Stars(pattern) => pattern.matches_with(name, STARS),
            Self::Expression(expression) => expression.is_match(name),
            Self::Unknown => true,
        }
    }

    /// Whether a section for directories counts for this one. Those without a regular
    /// expression also count for everything below.
    pub fn fits_directory(&self, directory: &str) -> bool {
        let directory = directory.trim_end_matches('/');
        match self {
            Self::Text(text) => FilePath::new(&format!("{directory}/")).starts_with(text),
            Self::Stars(pattern) => FilePath::new(directory)
                .ancestors()
                .any(|path| pattern.matches_path_with(path, STARS)),
            Self::Expression(expression) => {
                expression.is_match(directory) || expression.is_match(&format!("{directory}/"))
            }
            Self::Unknown => true,
        }
    }

    /// Apache starts with the sections for the shortest paths.
    pub fn depth(&self) -> usize {
        match self {
            Self::Text(text) => parts(text),
            Self::Stars(pattern) => parts(pattern.as_str()),
            Self::Expression(_) | Self::Unknown => usize::MAX,
        }
    }

    /// Whether only hidden files fit, which 3lisx never delivers.
    pub fn is_for_hidden_files(&self) -> bool {
        match self {
            Self::Text(text) => text.starts_with('.'),
            Self::Stars(pattern) => pattern.as_str().starts_with('.'),
            Self::Expression(expression) => expression.as_str().starts_with(r"^\."),
            Self::Unknown => false,
        }
    }

    /// The requests for which a section for addresses counts.
    pub fn path(&self) -> Option<Path> {
        match self {
            Self::Text(text) => below(text),
            Self::Expression(known) => Some(Rule::read(known.as_str())?.path),
            Self::Stars(_) | Self::Unknown => None,
        }
    }
}

fn parts(path: &str) -> usize {
    path.split('/').filter(|part| !part.is_empty()).count()
}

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
fn literal(expression: &str) -> (String, &str) {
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
    use super::{Path, Pattern, Rule, expression};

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

    #[test]
    fn sections_count_below_their_directory() {
        let stars = Pattern::Stars(glob::Pattern::new("/home/*/www").unwrap());
        assert!(stars.fits_directory("/home/a/www/b"));
        assert!(!stars.fits_directory("/home/a/b/www"));
        let text = Pattern::Text("/srv/a/".into());
        assert!(text.fits_directory("/srv/a") && text.fits_directory("/srv/a/b"));
        assert!(!text.fits_directory("/srv/ab") && !text.fits_directory("/srv"));
        let expression = Pattern::Expression(expression("/\\.git", false).unwrap());
        assert!(expression.fits_directory("/srv/.git/x"));
    }
}
