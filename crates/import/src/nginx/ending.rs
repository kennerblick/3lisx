//! Regular expressions for paths that end like `.php`.

use elisx_config::check_path;

use crate::expression::literal;

/// Starts that fit every path, and whether this is also true for a file without a name.
const ANYWHERE: [(&str, bool); 8] = [
    ("", true),
    (".*", true),
    ("^.*", true),
    ("^/.*", true),
    (".+", false),
    ("^.+", false),
    ("^/.+", false),
    ("[^/]", false),
];

const OR_MORE: [&str; 4] = ["(/|$)", "($|/)", "(?:/|$)", "(?:$|/)"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ending {
    /// Only at or below this path, `/` for all.
    pub below: String,
    /// `.php` and others.
    pub endings: Vec<String>,
    /// Also `/a.php/b`.
    pub allows_more: bool,
    ignores_case: bool,
    /// Also `/.php`.
    allows_no_name: bool,
}

impl Ending {
    /// `None` if it is more complicated than that.
    pub fn read(pattern: &str, ignores_case: bool) -> Option<Self> {
        let (start, rest) = pattern.split_once(r"\.")?;
        let more = OR_MORE.iter().find_map(|end| rest.strip_suffix(end));
        let names = more.or_else(|| rest.strip_suffix('$'))?;
        let group = names.strip_prefix('(').and_then(|n| n.strip_suffix(')'));
        let names = group.map_or(names, |group| group.strip_prefix("?:").unwrap_or(group));
        let endings = names.split('|').map(|name| ending(name, ignores_case));
        let (below, allows_no_name) = below(start)?;
        Some(Self {
            below,
            endings: endings.collect::<Option<_>>()?,
            allows_more: more.is_some(),
            ignores_case,
            allows_no_name,
        })
    }

    /// Whether it fits all paths that the route of 3lisx fits. The route always ignores the
    /// case and what follows the ending.
    pub fn is_complete(&self) -> bool {
        self.ignores_case && self.allows_more && self.allows_no_name
    }

    /// Whether it fits every path that `other` fits, if both have the same ending and place.
    pub fn includes(&self, other: &Self) -> bool {
        (self.ignores_case || !other.ignores_case)
            && (self.allows_more || !other.allows_more)
            && (self.allows_no_name || !other.allows_no_name)
    }
}

/// `.php` for `php`. 3lisx writes endings in lower case.
fn ending(name: &str, ignores_case: bool) -> Option<String> {
    let lower = name.to_ascii_lowercase();
    let is_usual = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric());
    (is_usual && (ignores_case || lower == name)).then(|| format!(".{lower}"))
}

fn below(start: &str) -> Option<(String, bool)> {
    if let Some((_, allows_no_name)) = ANYWHERE.iter().find(|(known, _)| *known == start) {
        return Some(("/".into(), *allows_no_name));
    }
    let (path, rest) = literal(start.strip_prefix('^')?);
    let allows_no_name = match rest {
        ".*" => true,
        ".+" => false,
        _ => return None,
    };
    (path.ends_with('/') && check_path(&path).is_ok()).then_some((path, allows_no_name))
}

#[cfg(test)]
mod tests {
    use super::Ending;

    fn read(pattern: &str) -> Option<(String, String, bool)> {
        let ending = Ending::read(pattern, false)?;
        Some((ending.below, ending.endings.join(" "), ending.allows_more))
    }

    #[test]
    fn usual_patterns_are_endings() {
        for (pattern, below, endings, allows_more) in [
            (r"\.php$", "/", ".php", false),
            (r"\.php(?:$|/)", "/", ".php", true),
            (r"[^/]\.php(/|$)", "/", ".php", true),
            (r"^/.+\.php$", "/", ".php", false),
            (r"\.(php|phtml)$", "/", ".php .phtml", false),
            (r"\.(?:js|mjs|css)$", "/", ".js .mjs .css", false),
            (r"^/portsentry/.*\.php$", "/portsentry/", ".php", false),
        ] {
            let expected = Some((below.into(), endings.into(), allows_more));
            assert_eq!(read(pattern), expected, "{pattern}");
        }
        for pattern in [
            r"\.php",
            r"\.ph",
            ".php$",
            r"\.PHP$",
            r"\.php[0-9]?$",
            r"\.(php|)$",
            r"\.tar\.gz$",
            r"/\.ht",
            r"/\.",
            r"^/index\.php$",
            r"^/a/[^/]+\.php$",
            r"^/port.*\.php$",
            r"^/a/../.*\.php$",
            r"^/(a|b)/.*\.php$",
            r"^/a\.b/.*\.php$",
            r"(?<!x)\.php$",
        ] {
            assert_eq!(read(pattern), None, "{pattern}");
        }
        assert!(Ending::read(r"\.PHP(/|$)", true).unwrap().is_complete());
        for (pattern, ignores_case) in [
            (r"\.php(/|$)", false),
            (r"\.php$", true),
            (r"[^/]\.php(/|$)", true),
        ] {
            let ending = Ending::read(pattern, ignores_case).unwrap();
            assert!(!ending.is_complete(), "{pattern}");
        }
    }
}
