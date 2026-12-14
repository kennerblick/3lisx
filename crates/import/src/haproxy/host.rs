//! How HAProxy compares the host that a visitor asked for.

use regex::Regex;

use super::Place;
use crate::expression::{expression, literal};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Exact,
    Begin,
    End,
    /// One or more whole parts of a name.
    Domain,
    Contains,
    Expression,
    Other,
}

impl Kind {
    /// What follows `_` in `hdr_beg` or `map_beg`, or `-m`.
    pub fn named(name: &str) -> Self {
        match name {
            "str" => Self::Exact,
            "beg" => Self::Begin,
            "end" => Self::End,
            "dom" => Self::Domain,
            "sub" => Self::Contains,
            "reg" => Self::Expression,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Pattern {
    kind: Kind,
    text: String,
    expression: Option<Regex>,
}

const BORDERS: [char; 4] = ['.', ':', '/', '?'];

impl Pattern {
    pub fn new(kind: Kind, text: &str, ignores_case: bool) -> Self {
        let text = match ignores_case && kind != Kind::Expression {
            true => text.to_lowercase(),
            false => text.to_owned(),
        };
        let (kind, text) = match (kind, fixed(&text)) {
            (Kind::Domain, _) => (kind, text.trim_matches(BORDERS).to_owned()),
            // `^a\.example$`
            (Kind::Expression, Some(fixed)) => (Kind::Exact, fixed),
            _ => (kind, text),
        };
        let expression = match kind {
            Kind::Expression => expression(&text, ignores_case),
            _ => None,
        };
        Self {
            kind,
            text,
            expression,
        }
    }

    /// `None` if the import cannot decide it, for example because the host is a wildcard.
    pub fn fits(&self, place: &Place, can_have_port: bool) -> Option<bool> {
        let fits = self.fits_text(&place.host);
        // The port is missing if something in front of HAProxy listens at the usual one.
        match fits {
            Some(false) if can_have_port => self.fits_text(&place.host_with_port()),
            _ => fits,
        }
    }

    fn fits_text(&self, value: &str) -> Option<bool> {
        if let Some(parent) = value.strip_prefix('*') {
            return self.fits_below(parent);
        }
        let text = self.text.as_str();
        Some(match self.kind {
            Kind::Exact => value == text,
            Kind::Begin => value.starts_with(text),
            Kind::End => value.ends_with(text),
            Kind::Domain => contains_name(value, text),
            Kind::Contains => value.contains(text),
            Kind::Expression => self.expression.as_ref()?.is_match(value),
            Kind::Other => return None,
        })
    }

    /// For all names with one part in front of this parent, which starts with a dot. Those
    /// that a configuration names have a site of their own.
    fn fits_below(&self, parent: &str) -> Option<bool> {
        let text = self.text.as_str();
        match self.kind {
            Kind::Exact => Some(false),
            Kind::End if parent.ends_with(text) => Some(true),
            Kind::End => match text.strip_suffix(parent) {
                Some(part) if !part.contains('.') => None,
                _ => Some(false),
            },
            Kind::Domain if contains_name(parent, text) => Some(true),
            Kind::Domain => {
                let (_, rest) = text.split_once('.')?;
                let after = parent.strip_prefix('.')?.strip_prefix(rest);
                match after.is_some_and(|after| after.starts_with(BORDERS)) {
                    true => None,
                    false => Some(false),
                }
            }
            Kind::Contains if parent.contains(text) => Some(true),
            Kind::Begin | Kind::Contains | Kind::Expression | Kind::Other => None,
        }
    }

    /// The names of hosts that it stands for. They can end with a port.
    pub fn hosts(&self) -> Vec<String> {
        let name = self.text.to_lowercase();
        let (parent, is_itself) = match (self.kind, name.strip_prefix('.')) {
            (Kind::Exact, _) => return vec![name],
            (Kind::End, Some(parent)) => (parent, false),
            (Kind::Domain | Kind::End, None) => (name.as_str(), true),
            _ => return Vec::new(),
        };
        // `www` alone can be part of any name.
        if !parent.contains('.') {
            return Vec::new();
        }
        let mut hosts = vec![format!("*.{parent}")];
        hosts.extend(is_itself.then(|| parent.to_owned()));
        hosts
    }
}

/// The only text that a regular expression fits.
fn fixed(expression: &str) -> Option<String> {
    match literal(expression.strip_prefix('^')?) {
        (text, "$") => Some(text),
        _ => None,
    }
}

/// Whether the text contains the name between two borders.
fn contains_name(text: &str, name: &str) -> bool {
    let mut found = text.match_indices(name);
    !name.is_empty()
        && found.any(|(start, _)| {
            let (before, after) = (&text[..start], &text[start + name.len()..]);
            (before.is_empty() || before.ends_with(BORDERS))
                && (after.is_empty() || after.starts_with(BORDERS))
        })
}
