//! Understands the patterns that `redirectRegex` usually has, such as
//! `^https?://www\.example\.com/(.*)` with `https://example.com/${1}`.

use super::middleware::Visit;

/// The target, or nothing if the pattern does not fit the visit. `None` if it is too
/// difficult.
pub fn redirect(pattern: &str, replacement: &str, visit: &Visit) -> Option<Option<String>> {
    let pattern = pattern.replace("\\/", "/");
    let pattern = pattern.strip_prefix('^').unwrap_or(&pattern);
    let schemes = [
        ("https?://", true, true),
        ("http://", true, false),
        ("https://", false, true),
    ];
    let (rest, http, https) = schemes
        .iter()
        .find_map(|(start, http, https)| Some((pattern.strip_prefix(start)?, *http, *https)))?;
    let rest = rest.strip_suffix('$').unwrap_or(rest);
    let rest = rest.strip_suffix("(.*)")?;
    let start = match rest.strip_suffix("/?") {
        Some(host) => literal(&format!("{host}/"))?,
        None => literal(rest)?,
    };
    let replacement = replacement
        .strip_suffix("${1}")
        .or(replacement.strip_suffix("$1"))?;
    if visit.host.starts_with('*') || replacement.contains(['$', '{', '}']) {
        return None;
    }

    let usual_port = if visit.is_https { 443 } else { 80 };
    let address = match visit.port == usual_port {
        true => format!("{}/", visit.host),
        false => format!("{}:{}/", visit.host, visit.port),
    };
    let is_scheme = if visit.is_https { https } else { http };
    let mut pairs = start.iter().zip(address.chars());
    if !is_scheme || !pairs.all(|(expected, c)| expected.is_none_or(|e| e == c)) {
        return Some(None);
    }
    // Longer patterns are only for some paths.
    let target = match address.get(start.len()..)?.strip_suffix('/') {
        Some(rest_of_host) => format!("{replacement}{rest_of_host}{{uri}}"),
        None => format!("{}{{uri}}", replacement.strip_suffix('/')?),
    };
    Some(Some(target))
}

/// The characters that a pattern stands for, with `None` for any. Only the simplest
/// patterns are possible.
fn literal(pattern: &str) -> Option<Vec<Option<char>>> {
    let mut characters = pattern.chars();
    let mut result = Vec::new();
    while let Some(c) = characters.next() {
        result.push(match c {
            '\\' => Some(characters.next().filter(|c| !c.is_ascii_alphanumeric())?),
            '.' => None,
            '/' | '-' | ':' => Some(c),
            _ if c.is_ascii_alphanumeric() => Some(c),
            _ => return None,
        });
    }
    Some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usual_patterns_are_understood() {
        let www = Visit {
            is_https: true,
            port: 443,
            host: "www.a.example",
        };
        let bare = Visit {
            host: "a.example",
            ..www
        };
        let patterns = [
            ("^https?://www\\.a\\.example/(.*)", "https://a.example/${1}"),
            ("^https?://www.a.example/?(.*)$", "https://a.example/$1"),
            ("^https:\\/\\/www\\.(.*)", "https://${1}"),
        ];
        for (pattern, replacement) in patterns {
            assert_eq!(
                redirect(pattern, replacement, &www),
                Some(Some("https://a.example{uri}".into())),
                "{pattern}"
            );
            assert_eq!(redirect(pattern, replacement, &bare), Some(None));
        }
        assert_eq!(
            redirect("^http://www.a.example/(.*)", "https://a.example/$1", &www),
            Some(None)
        );
    }

    #[test]
    fn other_patterns_are_not() {
        let visit = Visit {
            is_https: false,
            port: 80,
            host: "a.example",
        };
        for (pattern, replacement) in [
            ("^http://a.example/old/(.*)", "https://a.example/new"),
            ("^http://([^/]+)/(.*)", "https://${1}/${2}"),
            ("^http://a.example/(.*)", "https://b.example/x"),
            ("^http://a.example/(.*)", "https://b.example/?to=$1"),
            ("http://(.+)", "https://$1"),
            ("a.example", "b.example"),
        ] {
            assert_eq!(redirect(pattern, replacement, &visit), None, "{pattern}");
        }
    }
}
