//! What HAProxy does with the requests for a host, in the order in which it does it.

use super::{
    Context, Place,
    condition::Term,
    headers,
    known::explain,
    proxy::{Proxy, Rule},
    text,
};
use crate::{
    Level::{Differs, NotNeeded},
    arrange::Settings,
    directive::Directive,
    expression::below,
    route::{ALWAYS_TEMPORARY, Path},
};

const NO_OWN_PAGE: &str = "3lisx has no such page";
const OTHER_ADDRESS: &str = "the backend would get another address than the visitor asked for";

#[derive(Clone)]
pub enum What {
    Refuse(String),
    Redirect(String),
    /// Goes on behind all rules of `http-request`.
    Allow,
    /// The proxy with this number answers.
    Backend(usize),
    /// The servers of the same proxy answer.
    Servers,
}

pub struct Step<'a> {
    pub line: &'a Directive,
    pub term: Term,
    pub what: What,
}

pub struct Steps<'a> {
    pub list: Vec<Step<'a>>,
    /// The number of the first step that is no `http-request` any more.
    pub after_rules: usize,
    pub settings: Settings,
}

struct Collector<'c, 'a> {
    context: &'c mut Context<'a>,
    proxies: &'a [Proxy<'a>],
    proxy: &'a Proxy<'a>,
    place: &'c Place<'a>,
    steps: Steps<'a>,
}

/// `is_first` says whether the visitor connects to this proxy. Otherwise, another one has
/// chosen it as its backend.
pub fn collect<'a>(
    context: &mut Context<'a>,
    proxies: &'a [Proxy<'a>],
    proxy: &'a Proxy<'a>,
    place: &Place<'a>,
    is_first: bool,
) -> Steps<'a> {
    let mut collector = Collector {
        context,
        proxies,
        proxy,
        place,
        steps: Steps {
            list: Vec::new(),
            after_rules: 0,
            settings: Settings::default(),
        },
    };
    for rule in &proxy.rules {
        collector.setting(rule);
    }
    for rule in proxy.named("http-request") {
        collector.request(rule);
    }
    collector.steps.after_rules = collector.steps.list.len();
    if let Some(rule) = proxy.last("stats") {
        let mut lines = proxy.named("stats");
        let uri = lines.rfind(|rule| rule.word(0) == "uri");
        let uri = uri.map_or("/haproxy?stats", |rule| rule.word(1));
        let path = uri.split('?').next().unwrap_or_default();
        collector.own_page(rule.line, below(path));
    }
    for rule in proxy.named("redirect") {
        collector.redirect(rule, rule.words);
    }
    if is_first {
        collector.choice();
    }
    if proxy.is_backend() {
        collector.always(proxy.section, What::Servers);
    }
    collector.steps
}

impl<'a> Collector<'_, 'a> {
    fn add(&mut self, line: &'a Directive, term: Term, what: What) {
        self.steps.list.push(Step { line, term, what });
    }

    fn always(&mut self, line: &'a Directive, what: What) {
        self.add(line, Term::always(), what);
    }

    /// For all requests that fit the condition of the rule.
    fn under_condition(&mut self, rule: &'a Rule<'a>, what: &What) {
        for term in rule.condition.terms(self.place) {
            self.add(rule.line, term, what.clone());
        }
    }

    /// Requests would be answered, but not as they should.
    fn doubt(&mut self, rule: &'a Rule<'a>, message: &str) {
        for mut term in rule.condition.terms(self.place) {
            term.is_partial = true;
            self.add(rule.line, term, What::Refuse(message.into()));
        }
    }

    /// Everything that has no place in the order.
    fn setting(&mut self, rule: &'a Rule<'a>) {
        let (line, name) = (rule.line, rule.line.name.as_str());
        let (place, word) = match name {
            "bind" | "default_backend" | "http-request" | "mode" | "redirect" | "server"
            | "default-server" | "server-template" | "dispatch" | "stats" | "use_backend"
            | "http-check" => return,
            "http-response" | "http-after-response" => return self.response(rule),
            "monitor-uri" => {
                let path = below(rule.word(0)).map(|path| Path::Exact(path.text().into()));
                return self.own_page(line, path);
            }
            "option" => match rule.word(0) {
                "httpchk" => return,
                "forwardfor" | "forwarded" => {
                    let given = rule.words.iter().position(|word| word == "header");
                    let header = given.map_or("x-forwarded-for", |given| rule.word(given + 1));
                    return self.backend_header(rule, header);
                }
                option => ("option", option),
            },
            "unique-id-header" => return self.backend_header(rule, rule.word(0)),
            "filter" => ("filter", rule.word(0)),
            "tcp-request" | "tcp-response" => match rule.word(0) {
                "inspect-delay" => ("tcp-request", "inspect-delay"),
                _ => ("tcp-request", action(rule.word(1))),
            },
            _ => ("", name),
        };
        if let Err(message) = explain(&mut self.context.notes, line, place, word) {
            let message = match word {
                "reject" | "silent-drop" => "3lisx cannot keep visitors out",
                _ => message,
            };
            self.doubt(rule, message);
        }
    }

    fn backend_header(&mut self, rule: &'a Rule<'a>, name: &str) {
        match headers::for_backend(name) {
            Ok(message) => self.context.notes.add(NotNeeded, rule.line, message),
            Err(message) => self.doubt(rule, message),
        }
    }

    fn response(&mut self, rule: &'a Rule<'a>) {
        let terms = rule.condition.terms(self.place);
        if terms.is_empty() {
            return;
        }
        let action = action(rule.word(0));
        if ["add-header", "del-header", "set-header"].contains(&action) {
            let is_always = terms.contains(&Term::always());
            let settings = &mut self.steps.settings;
            return headers::apply(&mut self.context.notes, rule, is_always, settings);
        }
        let known = explain(&mut self.context.notes, rule.line, "http-response", action);
        if let Err(message) = known {
            self.doubt(rule, message);
        }
    }

    fn request(&mut self, rule: &'a Rule<'a>) {
        let refuse = |message: &str| What::Refuse(message.into());
        let what = match action(rule.word(0)) {
            "allow" => What::Allow,
            "redirect" => return self.redirect(rule, &rule.words[1..]),
            "deny" | "reject" | "silent-drop" | "tarpit" => {
                refuse("3lisx cannot keep visitors out")
            }
            "auth" => refuse("3lisx cannot ask visitors for a password"),
            "return" => refuse("a fixed answer is not possible"),
            "add-header" | "del-header" | "replace-header" | "replace-value" | "set-header" => {
                return match rule.condition.terms(self.place)[..] {
                    [] => {}
                    _ => self.backend_header(rule, rule.word(1)),
                };
            }
            "normalize-uri" | "replace-path" | "replace-pathq" | "replace-uri" | "set-path"
            | "set-pathq" | "set-query" | "set-uri" => refuse(OTHER_ADDRESS),
            action => {
                let notes = &mut self.context.notes;
                return match explain(notes, rule.line, "http-request", action) {
                    Ok(()) => {}
                    Err(message) => self.doubt(rule, message),
                };
            }
        };
        self.under_condition(rule, &what);
    }

    /// `words` start with the kind of the redirect.
    fn redirect(&mut self, rule: &'a Rule<'a>, words: &'a [String]) {
        let terms = rule.condition.terms(self.place);
        if terms.is_empty() {
            return;
        }
        let what = match text::target(self.context, rule.line, words, self.place) {
            Ok(target) => {
                self.context.notes.add(Differs, rule.line, ALWAYS_TEMPORARY);
                What::Redirect(target)
            }
            Err(message) => What::Refuse(message.into()),
        };
        for term in terms {
            self.add(rule.line, term, what.clone());
        }
    }

    /// HAProxy answers there itself.
    fn own_page(&mut self, line: &'a Directive, path: Option<Path>) {
        let Some(path) = path.filter(|path| path.text() != "/") else {
            return self.always(line, What::Refuse(NO_OWN_PAGE.into()));
        };
        let message = "3lisx has no such page, and the backend could have one, too, so requests \
                       for it are sent to the start page instead";
        self.context.notes.add(Differs, line, message);
        let term = Term {
            path,
            ..Term::always()
        };
        self.add(line, term, What::Redirect(self.place.origin() + "/"));
    }

    /// `use_backend` and what counts if none of them fits.
    fn choice(&mut self) {
        let usual = self.proxy.last("default_backend");
        let usual = usual.map(|rule| (rule.line, self.backend(rule.word(0))));
        for rule in self.proxy.named("use_backend") {
            let terms = rule.condition.terms(self.place);
            if terms.is_empty() {
                continue;
            }
            let name = text::fixed(self.context, rule.line, self.place, rule.word(0));
            let is_fixed = !rule.word(0).contains('%');
            let what = match name.map(|name| self.backend(&name)) {
                None => {
                    let message = "only fixed names are possible, and those from a map with hosts";
                    What::Refuse(message.into())
                }
                // HAProxy goes on with the usual backend if the name from a map is unknown.
                Some(What::Refuse(message)) if !is_fixed => {
                    let usual = usual.as_ref().map(|(_, what)| what.clone());
                    usual.unwrap_or(What::Refuse(message))
                }
                Some(what) => what,
            };
            for term in terms {
                self.add(rule.line, term, what.clone());
            }
        }
        if let Some((line, what)) = usual {
            self.always(line, what);
        }
    }

    fn backend(&self, name: &str) -> What {
        let mut proxies = self.proxies.iter();
        let number = proxies.position(|proxy| proxy.is_backend() && proxy.name() == name);
        match number {
            Some(number) => What::Backend(number),
            None => What::Refuse(UNKNOWN_BACKEND.into()),
        }
    }
}

const UNKNOWN_BACKEND: &str = "there is no such backend for HTTP";

/// `set-var` of `set-var(txn.a)`.
fn action(word: &str) -> &str {
    word.split('(').next().unwrap_or_default()
}
