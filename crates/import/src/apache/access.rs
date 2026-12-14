//! Whom Apache lets in.

use crate::directive::Directive;

/// Those before Apache 2.4, and one that changes how all of them work together.
const OLD: [&str; 5] = ["allow", "authmerging", "deny", "order", "satisfy"];

/// From the most open to the most closed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Access {
    Everybody,
    /// 3lisx cannot decide who.
    Selected,
    Nobody,
}

impl Access {
    pub fn message(self) -> &'static str {
        match self {
            Self::Everybody => "everybody may see this",
            Self::Selected => "3lisx cannot keep visitors out, so what this protects is left out",
            Self::Nobody => "Apache gives this to nobody, and 3lisx cannot refuse it",
        }
    }
}

/// What the settings of a section say, with the one that is the reason. `None` if they say
/// nothing about it.
pub fn of(lines: &[Directive]) -> Option<(Access, &Directive)> {
    // One of several requirements is enough.
    let new = requirements(lines).min_by_key(|(access, _)| *access);
    let strictest = |one: Option<(Access, _)>, other| {
        let both = one.into_iter().chain(other);
        both.max_by_key(|(access, _)| *access)
    };
    let limits = lines.iter().filter(|line| line.name.starts_with("<limit"));
    let limits = limits.filter_map(|line| {
        let (access, line) = of(line.children())?;
        // It does not count for all methods.
        (access != Access::Everybody).then_some((Access::Selected, line))
    });
    limits.fold(strictest(new, old(lines)), |result, limit| {
        strictest(result, Some(limit))
    })
}

/// Whether the name belongs to these settings.
pub fn is_about_access(name: &str) -> bool {
    OLD.contains(&name)
        || name.starts_with("<limit")
        || name.trim_start_matches('<').starts_with("require")
}

fn requirements(lines: &[Directive]) -> impl Iterator<Item = (Access, &Directive)> {
    lines.iter().filter_map(|line| {
        let inner = || requirements(line.children());
        match line.name.as_str() {
            "require" => {
                let words: Vec<String> = line.arguments.iter().map(|w| w.to_lowercase()).collect();
                let words: Vec<&str> = words.iter().map(String::as_str).collect();
                let access = match words[..] {
                    ["all", "granted"] => Access::Everybody,
                    ["all", "denied"] => Access::Nobody,
                    _ => Access::Selected,
                };
                Some((access, line))
            }
            "<requireany>" => inner().min_by_key(|(access, _)| *access),
            "<requireall>" => inner().max_by_key(|(access, _)| *access),
            "<requirenone>" => Some((Access::Selected, line)),
            _ => None,
        }
    })
}

/// The settings before Apache 2.4, which still work.
fn old(lines: &[Directive]) -> Option<(Access, &Directive)> {
    let is_old = |line: &&Directive| OLD.contains(&&*line.name);
    let mut lines = lines.iter().filter(is_old).peekable();
    let first = *lines.peek()?;
    let mut allows_first = false;
    let (mut allows_all, mut denies_all, mut has_others) = (false, false, None);
    for line in lines {
        let words = line.arguments.join(" ").to_lowercase();
        match (line.name.as_str(), words.as_str()) {
            ("order", words) => allows_first = words.replace(' ', "") == "allow,deny",
            ("allow", "from all") => allows_all = true,
            ("deny", "from all") => denies_all = true,
            _ => has_others = Some(line),
        }
    }
    if let Some(line) = has_others {
        return Some((Access::Selected, line));
    }
    // What is named last in the order wins, and is also the default.
    let access = match allows_first {
        true if allows_all && !denies_all => Access::Everybody,
        false if allows_all || !denies_all => Access::Everybody,
        _ => Access::Nobody,
    };
    Some((access, first))
}

#[cfg(test)]
mod tests {
    use super::{Access, of};
    use crate::{
        apache::{disk::Disk, reader::Reader},
        note::Notes,
    };

    #[test]
    fn only_everybody_is_everybody() {
        for (text, expected) in [
            ("Options None", None),
            ("Require all granted", Some(Access::Everybody)),
            ("Require all denied", Some(Access::Nobody)),
            ("Require valid-user", Some(Access::Selected)),
            (
                "Require not ip 1.2.3.4\nRequire all denied",
                Some(Access::Selected),
            ),
            (
                "Require local\nRequire all granted",
                Some(Access::Everybody),
            ),
            (
                "<RequireAll>\nRequire all granted\nRequire not ip 1.2.3.4\n</RequireAll>",
                Some(Access::Selected),
            ),
            (
                "<RequireAny>\nRequire all granted\nRequire local\n</RequireAny>",
                Some(Access::Everybody),
            ),
            ("Order allow,deny\nAllow from all", Some(Access::Everybody)),
            ("Order allow,deny", Some(Access::Nobody)),
            (
                "Order allow,deny\nAllow from all\nDeny from all",
                Some(Access::Nobody),
            ),
            ("Order deny,allow\nDeny from all", Some(Access::Nobody)),
            ("Order deny,allow", Some(Access::Everybody)),
            (
                "Order deny,allow\nDeny from all\nAllow from 1.2.3.4",
                Some(Access::Selected),
            ),
            ("Require all granted\nDeny from all", Some(Access::Nobody)),
            ("Require all granted\nSatisfy any", Some(Access::Selected)),
            (
                "<Limit POST>\nRequire valid-user\n</Limit>",
                Some(Access::Selected),
            ),
            (
                "Require all granted\nAuthMerging And",
                Some(Access::Selected),
            ),
        ] {
            let mut notes = Notes::default();
            let mut reader = Reader::new(&mut notes, &|_| None, Disk::Listed(&[]), "/".into());
            let lines = reader.read("a", text).unwrap();
            assert_eq!(of(&lines).map(|(access, _)| access), expected, "{text}");
        }
    }
}
