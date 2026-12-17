//! `frontend`, `backend` and `listen` with everything that counts for them.

use std::{collections::HashMap, rc::Rc};

use super::{
    Context,
    condition::{Acls, Condition},
    criterion::Criterion,
};
use crate::{
    Level::{LeftOut, NotNeeded},
    directive::Directive,
};

/// Settings that can end with `if` or `unless`.
const CONDITIONAL: [&str; 9] = [
    "http-after-response",
    "http-request",
    "http-response",
    "redirect",
    "stats",
    "tcp-request",
    "tcp-response",
    "use-server",
    "use_backend",
];

/// A line without its condition.
pub struct Rule<'a> {
    pub line: &'a Directive,
    pub words: &'a [String],
    pub condition: Condition,
}

impl<'a> Rule<'a> {
    pub fn word(&self, number: usize) -> &'a str {
        self.words.get(number).map_or("", String::as_str)
    }
}

pub struct Proxy<'a> {
    pub section: &'a Directive,
    pub rules: Vec<Rule<'a>>,
}

impl<'a> Proxy<'a> {
    pub fn name(&self) -> &'a str {
        self.section.argument(0)
    }

    /// Whether visitors can connect to it.
    pub fn is_open(&self) -> bool {
        self.section.name != "backend"
    }

    pub fn is_backend(&self) -> bool {
        self.section.name != "frontend"
    }

    pub fn named(&self, name: &str) -> impl DoubleEndedIterator<Item = &Rule<'a>> {
        self.rules.iter().filter(move |rule| rule.line.name == name)
    }

    /// Where this one counts.
    pub fn last(&self, name: &str) -> Option<&Rule<'a>> {
        self.named(name).next_back()
    }

    pub fn option(&self, name: &str) -> Option<&Rule<'a>> {
        let mut options = self.named("option").rev();
        options.find(|rule| rule.word(0) == name)
    }
}

/// All that 3lisx could do something with.
pub fn collect<'a>(context: &mut Context, sections: &'a [Directive]) -> Vec<Proxy<'a>> {
    let mut defaults: HashMap<&str, Vec<&Directive>> = HashMap::new();
    let mut last = Vec::new();
    let mut proxies = Vec::new();
    for section in sections {
        let is_defaults = section.name == "defaults";
        if !is_defaults && !["backend", "frontend", "listen"].contains(&&*section.name) {
            continue;
        }
        let from = section.arguments.iter().position(|word| word == "from");
        let mut lines = match from.map(|from| section.argument(from + 1)) {
            Some(name) => defaults.get(name).cloned().unwrap_or_default(),
            None if is_defaults => Vec::new(),
            None => last.clone(),
        };
        for line in section.children() {
            match line.name.as_str() {
                "no" => lines.retain(|known: &&Directive| !is_revoked(known, line)),
                _ => lines.push(line),
            }
        }
        if is_defaults {
            defaults.insert(section.argument(0), lines.clone());
            last = lines;
        } else if is_used(context, section, &lines) {
            proxies.push(read(context, section, &lines));
        }
    }
    proxies
}

/// Whether `no option httplog` means this line.
fn is_revoked(line: &Directive, no: &Directive) -> bool {
    let is_same = line.name == no.argument(0);
    is_same && (line.name != "option" || line.argument(0) == no.argument(1))
}

fn is_used(context: &mut Context, section: &Directive, lines: &[&Directive]) -> bool {
    let notes = &mut context.notes;
    let mut switches = lines.iter().rev();
    let switch = switches.find(|line| ["disabled", "enabled"].contains(&&*line.name));
    if switch.is_some_and(|line| line.name == "disabled") {
        notes.add(NotNeeded, section, "HAProxy does not use it, either");
        return false;
    }
    let mode = lines.iter().rev().find(|line| line.name == "mode");
    if mode.map(|line| line.argument(0)) != Some("http") {
        let message = format!(
            "3lisx only speaks HTTP, so {:?} still needs HAProxy",
            section.argument(0)
        );
        notes.add(LeftOut, section, message);
        return false;
    }
    let has = |name: &str| lines.iter().any(|line| line.name == name);
    let serves = [
        "default_backend",
        "server",
        "server-template",
        "use_backend",
    ];
    if section.name != "backend" && has("stats") && !serves.into_iter().any(has) {
        let message = "it only shows statistics of HAProxy";
        notes.add(NotNeeded, section, message);
        return false;
    }
    true
}

fn read<'a>(context: &mut Context, section: &'a Directive, lines: &[&'a Directive]) -> Proxy<'a> {
    let mut criteria: HashMap<&str, Vec<Criterion>> = HashMap::new();
    for line in lines.iter().filter(|line| line.name == "acl") {
        let words = line.arguments.get(1..).unwrap_or_default();
        let criterion = Criterion::read(context, line, words);
        criteria
            .entry(line.argument(0))
            .or_default()
            .push(criterion);
    }
    let criteria = criteria.into_iter();
    let acls: Acls = criteria.map(|(name, list)| (name, Rc::new(list))).collect();
    let others = lines.iter().filter(|line| line.name != "acl");
    let rules = others.map(|&line| {
        let words = line.arguments.as_slice();
        let keyword = words
            .iter()
            .position(|word| word == "if" || word == "unless");
        let keyword = keyword.filter(|_| CONDITIONAL.contains(&line.name.as_str()));
        let (words, condition) = words.split_at(keyword.unwrap_or(words.len()));
        Rule {
            line,
            words,
            condition: Condition::read(context, line, condition, &acls),
        }
    });
    Proxy {
        section,
        rules: rules.collect(),
    }
}
