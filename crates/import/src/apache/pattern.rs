//! What sections apply to: paths, patterns with stars, and regular expressions.

use std::path::Path as FilePath;

use glob::MatchOptions;
use regex::Regex;

use crate::{
    directive::Directive,
    expression::{Rule, below, expression},
    route::Path,
};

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

#[cfg(test)]
mod tests {
    use super::{Pattern, expression};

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
