use elisx_config::{check_host, check_path};

use crate::output::covers;

const DEEPEST: usize = 32;

/// `(a || b) && (c || d) && …` grows quickly when it is written without parentheses.
const MOST_CASES: usize = 256;

/// One way to fulfil a rule. The rule is for all requests that fit one of its cases.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Case {
    pub hosts: Hosts,
    pub path: Path,
    /// There are more conditions, so some requests go elsewhere.
    pub is_partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hosts {
    All,
    One(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Path {
    Exact(String),
    /// Traefik compares it as text, so `/a` also stands for `/ab`.
    Prefix(String),
}

impl Case {
    /// For a rule that is not understood. Every request could fit.
    pub fn unknown() -> Self {
        Self {
            hosts: Hosts::All,
            path: Path::everything(),
            is_partial: true,
        }
    }

    pub fn is_for(&self, host: &str) -> bool {
        match &self.hosts {
            Hosts::All => true,
            Hosts::One(own) => own == host || covers(own, host),
        }
    }
}

impl Path {
    fn everything() -> Self {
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

/// `None` if it is not a rule. 3lisx only knows `Host`, `Path` and `PathPrefix`, all other
/// conditions make a case partial.
pub fn parse(rule: &str) -> Option<Vec<Case>> {
    let mut parser = Parser { rest: rule };
    let cases = parser.either(0)?;
    let is_complete = parser.rest.trim().is_empty();
    is_complete.then(|| cases.iter().map(case).collect())
}

#[derive(Debug, Clone)]
enum Condition {
    Host(String),
    Path(Path),
    Always,
    Other,
}

/// All conditions have to be true.
type Conditions = Vec<Condition>;

fn case(conditions: &Conditions) -> Case {
    let mut case = Case::unknown();
    case.is_partial = false;
    let (mut hosts, mut paths) = (0, 0);
    for condition in conditions {
        match condition {
            Condition::Host(host) if check_host(host).is_ok() => {
                case.hosts = Hosts::One(host.clone());
                hosts += 1;
            }
            Condition::Path(path) if is_fixed(path.text()) => {
                case.path = path.clone();
                paths += 1;
            }
            Condition::Always => {}
            _ => case.is_partial = true,
        }
    }
    if hosts > 1 || paths > 1 {
        return Case::unknown();
    }
    case
}

/// Older versions allow patterns in braces.
fn is_fixed(path: &str) -> bool {
    check_path(path).is_ok() && !path.contains(['{', '}'])
}

/// How redirects to HTTPS are often written.
fn is_any_host(pattern: &str) -> bool {
    let pattern = match pattern.strip_prefix('{').and_then(|p| p.strip_suffix('}')) {
        Some(named) => named.split_once(':').map_or("", |(_, pattern)| pattern),
        None => pattern,
    };
    matches!(pattern, ".+" | ".*" | "^.+$" | "^.*$")
}

struct Parser<'a> {
    rest: &'a str,
}

impl<'a> Parser<'a> {
    fn either(&mut self, depth: usize) -> Option<Vec<Conditions>> {
        let mut cases = self.both(depth)?;
        while self.take("||") {
            cases.extend(self.both(depth)?);
        }
        (cases.len() <= MOST_CASES).then_some(cases)
    }

    fn both(&mut self, depth: usize) -> Option<Vec<Conditions>> {
        let mut cases = self.single(depth)?;
        while self.take("&&") {
            let others = self.single(depth)?;
            if cases.len() * others.len() > MOST_CASES {
                return None;
            }
            let with_others = |case: &Conditions| {
                let combined = others.iter().map(|other| [&case[..], other].concat());
                combined.collect::<Vec<_>>()
            };
            cases = cases.iter().flat_map(with_others).collect();
        }
        Some(cases)
    }

    fn single(&mut self, depth: usize) -> Option<Vec<Conditions>> {
        if depth > DEEPEST {
            return None;
        }
        if self.take("!") {
            self.single(depth + 1)?;
            return Some(vec![vec![Condition::Other]]);
        }
        if self.take("(") {
            let cases = self.either(depth + 1)?;
            return self.take(")").then_some(cases);
        }
        let (name, rest) = self.rest.trim_start().split_once('(')?;
        self.rest = rest;
        let mut values = Vec::new();
        while !self.take(")") {
            values.push(self.text()?);
            self.take(",");
        }
        let condition = |value: &str| match name.trim().to_ascii_lowercase().as_str() {
            "host" => Condition::Host(value.to_ascii_lowercase()),
            "path" => Condition::Path(Path::Exact(value.into())),
            "pathprefix" => Condition::Path(Path::Prefix(value.into())),
            "hostregexp" if is_any_host(value) => Condition::Always,
            _ => Condition::Other,
        };
        if name.contains([')', '&', '|']) || values.is_empty() {
            return None;
        }
        Some(values.into_iter().map(|v| vec![condition(v)]).collect())
    }

    fn text(&mut self) -> Option<&'a str> {
        let rest = self.rest.trim_start();
        let quote = rest.chars().next().filter(|c| ['`', '"'].contains(c))?;
        let (text, rest) = rest[1..].split_once(quote)?;
        self.rest = rest;
        Some(text)
    }

    fn take(&mut self, symbol: &str) -> bool {
        let rest = self.rest.trim_start().strip_prefix(symbol);
        self.rest = rest.unwrap_or(self.rest);
        rest.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn describe(rule: &str) -> Option<Vec<String>> {
        let describe = |case: Case| {
            let host = match case.hosts {
                Hosts::All => "*".into(),
                Hosts::One(host) => host,
            };
            let path = match case.path {
                Path::Exact(path) => format!("={path}"),
                Path::Prefix(path) => path,
            };
            let partial = if case.is_partial { "?" } else { "" };
            format!("{host}{path}{partial}")
        };
        parse(rule).map(|cases| cases.into_iter().map(describe).collect())
    }

    #[test]
    fn rules_become_cases() {
        for (rule, expected) in [
            ("Host(`a.example`)", &["a.example/"][..]),
            (
                "Host(`A.example`, `b.example`)",
                &["a.example/", "b.example/"],
            ),
            (
                "(Host(`a.example`) || Host(\"b.example\")) && (Path(`/x`)||PathPrefix(`/y/`))",
                &[
                    "a.example=/x",
                    "a.example/y/",
                    "b.example=/x",
                    "b.example/y/",
                ],
            ),
            ("PathPrefix(`/api`)", &["*/api"]),
            ("Host(`a.example`) && Method(`GET`)", &["a.example/?"]),
            ("Host(`a.example`) && !Path(`/x`)", &["a.example/?"]),
            ("Header(`X`, `y`) && Path(`/x`)", &["*=/x?", "*=/x?"]),
            ("HostRegexp(`a.+`) && PathPrefix(`/x`)", &["*/x?"]),
            ("HostRegexp(`{any:.+}`)", &["*/"]),
            ("Host(`**.a.example`)", &["*/?"]),
            ("Host(`a.example`) && Host(`b.example`)", &["*/?"]),
            ("Host(`a.example`) && Path(`/{id}`)", &["a.example/?"]),
        ] {
            assert_eq!(describe(rule).unwrap(), expected, "{rule}");
        }
    }

    #[test]
    fn nonsense_is_no_rule() {
        let deep = "(".repeat(100_000);
        let wide = ["(Path(`/a`) || Path(`/b`))"; 30].join(" && ");
        for rule in [
            "",
            "Host",
            "Host(",
            "Host()",
            "Host(`a`",
            "Host('a')",
            "Host(`a`) Host(`b`)",
            "Host(`a`) &&",
            "Host:a.example",
            "(Host(`a`)",
            &deep,
            &wide,
        ] {
            assert_eq!(parse(rule), None, "{rule:.40}");
        }
    }
}
