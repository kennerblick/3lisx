use crate::fetch::AGENT;

/// The rules of `robots.txt` for the survey (RFC 9309): its own group if there is one,
/// otherwise the one for all. The longest matching rule wins, `Allow` on a tie.
/// ponytail: `*` and `$` in paths end the prefix; enough for the usual files.
#[derive(Default)]
pub struct Robots(Rules);

/// More than RFC 9309 asks for.
const MOST_LINES: usize = 10_000;

/// Path prefixes, and whether they are allowed.
type Rules = Vec<(String, bool)>;

impl Robots {
    pub fn parse(text: &str) -> Self {
        let mut groups: Vec<(Vec<String>, Rules)> = Vec::new();
        let mut in_agents = false;
        for line in text.lines().take(MOST_LINES) {
            let line = line.split('#').next().unwrap_or_default();
            let Some((field, value)) = line.split_once(':') else {
                continue;
            };
            let (field, value) = (field.trim().to_ascii_lowercase(), value.trim());
            match field.as_str() {
                "user-agent" => {
                    if !in_agents {
                        groups.push((Vec::new(), Vec::new()));
                    }
                    in_agents = true;
                    if let Some((agents, _)) = groups.last_mut() {
                        agents.push(value.to_ascii_lowercase());
                    }
                }
                "allow" | "disallow" => {
                    in_agents = false;
                    let prefix = value.split(['*', '$']).next().unwrap_or_default();
                    if let Some((_, rules)) = groups.last_mut()
                        && !value.is_empty()
                    {
                        rules.push((prefix.to_owned(), field == "allow"));
                    }
                }
                _ => {}
            }
        }
        let applies = |name: &str| {
            groups
                .iter()
                .find(|(agents, _)| agents.iter().any(|agent| agent == name))
        };
        match applies(AGENT).or_else(|| applies("*")) {
            Some((_, rules)) => Self(rules.clone()),
            None => Self::default(),
        }
    }

    pub fn allows(&self, path: &str) -> bool {
        let matching = self
            .0
            .iter()
            .filter(|(prefix, _)| path.starts_with(prefix.as_str()));
        let longest = matching.max_by_key(|(prefix, allow)| (prefix.len(), *allow));
        longest.is_none_or(|(_, allow)| *allow)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_group_and_the_longest_rule_count() {
        let robots = Robots::parse(
            "User-agent: *\nDisallow: /\n\n\
             User-agent: other\nUser-agent: 3lisx-survey\nDisallow: /private\n\
             Allow: /private/open # comment\nDisallow: /search*q=\n",
        );
        assert!(robots.allows("/"));
        assert!(!robots.allows("/private/x"));
        assert!(robots.allows("/private/open/x"));
        assert!(!robots.allows("/search?q=1"));

        let all = Robots::parse("User-agent: *\nDisallow: /admin\nDisallow:\n");
        assert!(!all.allows("/admin/x") && all.allows("/shop"));
        assert!(Robots::parse("").allows("/anything"));
    }
}
