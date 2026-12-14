//! `RewriteRule` with its conditions. Only redirects can be translated.

use super::{
    Place,
    target::{Found, expand, status},
};
use crate::{
    Level::{Differs, NotNeeded},
    directive::Directive,
    expression::{Rule as Expression, expression},
    note::Notes,
    route::Path,
};

const ORIGINAL: &str = "3lisx always uses the original path";
const TOO_COMPLICATED: &str = "this rule is too complicated for the import";

/// What a rule does with the requests of a host.
#[derive(Debug, PartialEq, Eq)]
pub enum Effect {
    Redirect(Path, String),
    /// Nothing that matters for 3lisx, with the reason.
    Nothing(&'static str),
    /// 3lisx cannot do it. The path is `None` if any request could be affected.
    Impossible(Option<Path>, &'static str),
}

/// What is known about a condition for all requests of a host.
enum Truth {
    Yes(Vec<String>),
    No,
    Unknown,
    /// It asks for WebSocket.
    Upgrade,
}

struct Flags(Vec<String>);

impl Flags {
    /// The flags of the argument with this number, such as `[L,R=301]`.
    fn read(line: &Directive, number: usize) -> Self {
        let text = line.argument(number);
        let text = text.trim_start_matches('[').trim_end_matches(']');
        let flags = text.split(',').map(|flag| flag.trim().to_lowercase());
        Self(flags.filter(|flag| !flag.is_empty()).collect())
    }

    fn has(&self, short: &str, long: &str) -> bool {
        self.value(short, long).is_some()
    }

    /// The value of a flag, or an empty text if it has none.
    fn value(&self, short: &str, long: &str) -> Option<&str> {
        self.0.iter().find_map(|flag| {
            let (name, value) = flag.split_once('=').unwrap_or((flag, ""));
            [short, long].contains(&name).then_some(value)
        })
    }

    fn are_only(&self, names: &[&str]) -> bool {
        self.0.iter().all(|flag| {
            let name = flag.split(['=', ':']).next().unwrap_or_default();
            names.contains(&name)
        })
    }
}

/// Every rule with its conditions.
pub fn rules(lines: &[Directive]) -> Vec<(&Directive, Vec<&Directive>)> {
    let mut conditions = Vec::new();
    let mut rules = Vec::new();
    for line in lines {
        match line.name.as_str() {
            "rewritecond" => conditions.push(line),
            "rewriterule" => rules.push((line, std::mem::take(&mut conditions))),
            _ => {}
        }
    }
    rules
}

/// `None` if the rule never counts for the host.
pub fn effect(place: &Place, rule: &Directive, conditions: &[&Directive]) -> Option<Effect> {
    let flags = Flags::read(rule, 2);
    let mut groups = vec![Truth::No];
    let mut is_only_for_upgrades = false;
    let mut found = Vec::new();
    for condition in conditions {
        let truth = examine(place, condition);
        is_only_for_upgrades |= matches!(truth, Truth::Upgrade);
        if let Truth::Yes(captures) = &truth {
            found.clone_from(captures);
        }
        // Those with `OR` form a group with the next one.
        if let Some(group) = groups.last_mut() {
            *group = match (std::mem::replace(group, Truth::No), truth) {
                (Truth::Yes(_), _) | (_, Truth::Yes(_)) => Truth::Yes(Vec::new()),
                (Truth::No, Truth::No) => Truth::No,
                _ => Truth::Unknown,
            };
        }
        if !Flags::read(condition, 2).has("or", "ornext") {
            if matches!(groups.last(), Some(Truth::No)) {
                return None;
            }
            groups.push(Truth::No);
        }
    }
    let is_certain = groups.iter().all(|group| !matches!(group, Truth::Unknown));
    if is_only_for_upgrades && flags.has("p", "proxy") {
        return Some(Effect::Nothing(
            "connections for WebSocket go to the same backend as all other requests",
        ));
    }
    let expression = Expression::read(rule.argument(0));
    let path = expression.as_ref().map(|known| known.path.clone());
    let path = path.filter(|_| is_certain);
    let target = rule.argument(1);
    if target == "-" && flags.are_only(&["e", "env", "ne", "nc", "pt", "passthrough"]) {
        return Some(Effect::Nothing(
            "only sets variables, and backends get the header Authorization anyway",
        ));
    }
    let code = flags.value("r", "redirect");
    let is_redirect = match code {
        Some(code) => code.is_empty() || status(code) == Some(true),
        None => target.starts_with("http://") || target.starts_with("https://"),
    };
    let usual = [
        "end", "l", "last", "nc", "ne", "noescape", "qsa", "qsappend", "r", "redirect",
    ];
    if target == "-" || !is_redirect || !flags.are_only(&usual) {
        return Some(Effect::Impossible(path, ORIGINAL));
    }
    let (Some(path), Some(expression)) = (path, expression) else {
        return Some(Effect::Impossible(None, TOO_COMPLICATED));
    };
    let found = Found {
        before_first: expression.before_first.as_deref(),
        conditions: &found,
    };
    Some(match expand(place, target, &found) {
        Ok(target) => Effect::Redirect(path, target),
        Err(message) => Effect::Impossible(Some(path), message),
    })
}

fn examine(place: &Place, condition: &Directive) -> Truth {
    let (tested, wanted) = (condition.argument(0), condition.argument(1));
    let (is_wanted, wanted) = match wanted.strip_prefix('!') {
        Some(wanted) => (false, wanted),
        None => (true, wanted),
    };
    let tested_name = tested.to_lowercase();
    if ["%{http:upgrade}", "%{http:connection}"].contains(&&*tested_name) && is_wanted {
        return Truth::Upgrade;
    }
    // 3lisx answers the questions of certificate authorities before anything else.
    let is_proof = wanted
        .replace('\\', "")
        .contains(".well-known/acme-challenge");
    if is_proof && !is_wanted && tested == "%{REQUEST_URI}" {
        return Truth::Yes(Vec::new());
    }
    let Some(value) = constant(place, tested) else {
        return Truth::Unknown;
    };
    let ignores_case = Flags::read(condition, 2).has("nc", "nocase");
    let captures = if let Some(wanted) = wanted.strip_prefix('=') {
        let wanted = wanted.trim_matches('"');
        let is_same = match ignores_case {
            true => value.eq_ignore_ascii_case(wanted),
            false => value == wanted,
        };
        is_same.then(Vec::new)
    } else if wanted.is_empty() || wanted.starts_with(['<', '>', '-']) {
        return Truth::Unknown;
    } else {
        let Some(expression) = expression(wanted, ignores_case) else {
            return Truth::Unknown;
        };
        expression.captures(&value).map(|captures| {
            let texts = captures
                .iter()
                .map(|text| text.map_or("", |text| text.as_str()));
            texts.map(str::to_owned).collect()
        })
    };
    match (captures, is_wanted) {
        (Some(captures), true) => Truth::Yes(captures),
        (None, false) => Truth::Yes(Vec::new()),
        _ => Truth::No,
    }
}

/// The value that variables have in all requests of the host.
fn constant(place: &Place, tested: &str) -> Option<String> {
    let name = tested.strip_prefix("%{")?.strip_suffix('}')?;
    let is_one_host = !place.host.starts_with("*.");
    Some(match name {
        "HTTPS" if place.is_https() => "on".into(),
        "HTTPS" => "off".into(),
        "REQUEST_SCHEME" => place.scheme().into(),
        "SERVER_PORT" => place.listener.address.port().to_string(),
        "SERVER_NAME" if is_one_host => place.host.clone(),
        "HTTP_HOST" if is_one_host && place.has_usual_port() => place.host.clone(),
        _ => return None,
    })
}

/// Rules in sections. Nothing but the replacement of missing files is harmless there.
pub fn explain_inner(
    notes: &mut Notes,
    section: &Directive,
    rule: &Directive,
) -> Result<(), &'static str> {
    let rules = rules(section.children());
    let conditions = rules.into_iter().find(|(line, _)| line.line == rule.line);
    let (_, conditions) = conditions.unwrap_or((rule, Vec::new()));
    let is_for_missing = |line: &&Directive| {
        line.argument(0).ends_with("%{REQUEST_FILENAME}") && line.argument(1) == "!-f"
    };
    let has_choice = |line: &&Directive| Flags::read(line, 2).has("or", "ornext");
    if conditions.iter().any(is_for_missing) && !conditions.iter().any(has_choice) {
        let message = "missing files lead to status 404, nothing else takes their place";
        notes.add(Differs, rule, message);
        return Ok(());
    }
    if rule.argument(0) == "^index\\.html$" && rule.argument(1) == "-" {
        notes.add(NotNeeded, rule, "3lisx delivers files as they are");
        return Ok(());
    }
    Err(ORIGINAL)
}
