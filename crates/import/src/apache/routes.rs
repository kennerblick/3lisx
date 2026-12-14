//! Follows a request in the order of Apache: rules of `mod_rewrite`, `ProxyPass`, `Redirect`,
//! `Alias`, and at last the files in `DocumentRoot`.

use std::{collections::HashSet, path::PathBuf};

use super::{
    Context, Place, files, headers,
    pattern::Pattern,
    proxy::{self, Pass},
    rewrite::{self, Effect},
    server::Server,
    target::{self, Found, expand},
};
use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    arrange::{Answer, Candidates, Settings, arrange},
    directive::Directive,
    expression::{Rule, below},
    note::Notes,
    route::{ALWAYS_TEMPORARY, Action, Path, literal},
};

const NO_PROGRAMS: &str = "3lisx does not run programs";
const NO_OWN_PAGE: &str = "3lisx has no such page";
const FIXED_ANSWER: &str = "a fixed answer is not possible";
const NO_EXPRESSION: &str = "this is too complicated for the import";

const ALIASES: [&str; 6] = [
    "alias",
    "aliasmatch",
    "scriptalias",
    "scriptaliasmatch",
    "wsgiscriptalias",
    "wsgiscriptaliasmatch",
];

const REDIRECTS: [&str; 4] = [
    "redirect",
    "redirectmatch",
    "redirectpermanent",
    "redirecttemp",
];

struct Walk<'c, 'a> {
    context: &'c mut Context<'a>,
    server: &'c Server<'a>,
    place: &'c Place,
    candidates: Candidates<'a>,
    settings: Settings,
    doubts: Vec<String>,
}

/// What 3lisx does for a host of a server.
pub fn convert<'a>(context: &mut Context<'a>, server: &Server<'a>, place: &Place) -> Answer {
    let settings = settings(&mut context.notes, server);
    let mut walk = Walk {
        context,
        server,
        place,
        candidates: Candidates::default(),
        settings,
        doubts: server.doubts.clone(),
    };
    walk.rules();
    let passes = passes(server);
    // Apache redirects before it asks who the visitor is, unless a backend comes first.
    walk.redirects(&Path::everything(), |path| {
        !passes.iter().any(|pass| overlaps(pass.path, path))
    });
    walk.locations(&passes);
    for pass in &passes {
        walk.pass(pass);
    }
    walk.rest(&Path::everything());
    let Walk {
        candidates,
        mut doubts,
        ..
    } = walk;
    let mut answer = arrange(&mut context.notes, &place.host, &candidates.0);
    answer.doubts.append(&mut doubts);
    let mut seen = HashSet::new();
    answer.doubts.retain(|doubt| seen.insert(doubt.clone()));
    answer
}

fn settings(notes: &mut Notes, server: &Server) -> Settings {
    let mut settings = Settings::default();
    for line in server.all("header") {
        headers::apply(notes, line, &mut settings);
    }
    let Some(line) = server.last("limitrequestbody") else {
        return settings;
    };
    match line.argument(0).parse::<u64>() {
        Ok(bytes) if bytes > 0 => {
            if bytes % (1 << 20) != 0 {
                notes.add(Differs, line, "rounded up to whole MiB");
            }
            let mib = u32::try_from(bytes.div_ceil(1 << 20)).unwrap_or(u32::MAX);
            settings.max_body_mib = Some(mib);
        }
        _ => notes.add(Differs, line, "3lisx always has a limit, see max_body_mib"),
    }
    settings
}

/// Every `ProxyPass` in the order in which Apache looks at them.
fn passes<'a>(server: &Server<'a>) -> Vec<Pass<'a>> {
    let mut passes = Vec::new();
    // The last location that fits counts.
    for section in server.locations().rev() {
        for line in section.line.named("proxypass") {
            passes.push(Pass {
                line,
                path: match &section.pattern {
                    Pattern::Text(_) => section.line.argument(0),
                    _ => "",
                },
                target: line.argument(0),
                options: line.arguments.get(1..).unwrap_or_default(),
            });
        }
    }
    for line in server.lines() {
        let path = match line.name.as_str() {
            "proxypass" => line.argument(0),
            "proxypassmatch" => "",
            _ => continue,
        };
        passes.push(Pass {
            line,
            path,
            target: line.argument(1),
            options: line.arguments.get(2..).unwrap_or_default(),
        });
    }
    passes
}

fn overlaps(path: &str, other: &Path) -> bool {
    let path = below(path).unwrap_or(Path::everything());
    path.and(other).is_some()
}

impl<'a> Walk<'_, 'a> {
    fn add(&mut self, line: &'a Directive, path: &Path, action: Action) {
        let result = Some((action, self.settings.clone()));
        let notes = &mut self.context.notes;
        self.candidates.add(notes, line, path, false, result);
    }

    /// Without a path, any request could be affected.
    fn refuse(&mut self, line: &'a Directive, path: Option<&Path>, message: &str) {
        let notes = &mut self.context.notes;
        notes.add(LeftOut, line, message);
        let everything = Path::everything();
        let (path, is_partial) = (path.unwrap_or(&everything), path.is_none());
        self.candidates.add(notes, line, path, is_partial, None);
    }

    fn not_needed(&mut self, line: &Directive, message: &str) {
        self.context.notes.add(NotNeeded, line, message);
    }

    /// The path inside of `part`, unless something answers there already.
    fn open(&self, path: &Path, part: &Path) -> Option<Path> {
        let path = path.and(part)?;
        (!self.candidates.covers(path)).then(|| path.clone())
    }

    fn rules(&mut self) {
        let engine = self.server.last("rewriteengine");
        if !engine.is_some_and(|line| line.argument(0).eq_ignore_ascii_case("on")) {
            return;
        }
        // Other than most settings, rules outside of a virtual host do not count in it.
        for (line, conditions) in rewrite::rules(self.server.own) {
            match rewrite::effect(self.place, line, &conditions) {
                None => {}
                Some(Effect::Nothing(message)) => self.not_needed(line, message),
                Some(Effect::Impossible(path, message)) => {
                    self.refuse(line, path.as_ref(), message);
                }
                Some(Effect::Redirect(path, target)) => self.redirect(line, &path, &target),
            }
        }
    }

    fn redirect(&mut self, line: &'a Directive, path: &Path, target: &str) {
        self.context.notes.add(Differs, line, ALWAYS_TEMPORARY);
        self.add(line, path, Action::Redirect(target.into()));
    }

    /// `choose` gets the path of each one.
    fn redirects(&mut self, part: &Path, choose: impl Fn(&Path) -> bool) {
        for line in self.server.own_first(&REDIRECTS) {
            let (is_redirect, words) = split_status(line);
            let source = words.first().map_or("", String::as_str);
            let target = words.get(1).map_or("", String::as_str);
            let is_expression = line.name == "redirectmatch";
            let rule = Rule::read(source).filter(|_| is_expression);
            let path = match is_expression {
                true => rule.as_ref().map(|rule| rule.path.clone()),
                false => below(source),
            };
            if !choose(path.as_ref().unwrap_or(&Path::everything())) {
                continue;
            }
            let Some(path) = path else {
                match source.trim_start_matches('^').starts_with(r"/\.") {
                    true => self.not_needed(line, files::HIDDEN),
                    false => self.refuse(line, None, NO_EXPRESSION),
                }
                continue;
            };
            let Some(path) = self.open(&path, part) else {
                continue;
            };
            if !is_redirect {
                self.refuse(line, Some(&path), FIXED_ANSWER);
                continue;
            }
            let found = Found {
                before_first: rule.as_ref().and_then(|rule| rule.before_first.as_deref()),
                conditions: &[],
            };
            let target = match is_expression {
                true => expand(self.place, target, &found).map(|target| (target, false)),
                false => target::below(self.place, source, target),
            };
            match target {
                Ok((target, is_shortened)) => {
                    if is_shortened {
                        let message = "addresses below this one and those with a ? also lead to \
                                       exactly this target";
                        self.context.notes.add(Differs, line, message);
                    }
                    self.redirect(line, &path, &target);
                }
                Err(message) => self.refuse(line, Some(&path), message),
            }
        }
    }

    /// Sections for addresses.
    fn locations(&mut self, passes: &[Pass]) {
        let server = self.server;
        for section in server.locations() {
            let path = section.pattern.path();
            let path = path.as_ref();
            if section.has_own_page {
                let everything = Path::everything();
                let wanted = path.unwrap_or(&everything);
                if !passes.iter().any(|pass| overlaps(pass.path, wanted)) {
                    self.not_needed(section.line, NO_OWN_PAGE);
                    continue;
                }
                let Some(path) = path else {
                    self.refuse(section.line, None, NO_OWN_PAGE);
                    continue;
                };
                let message = "the backend could have such a page, too, so requests for it are \
                               sent to the start page instead";
                self.context.notes.add(Differs, section.line, message);
                let start = format!("{}://{{host}}/", self.place.scheme());
                self.add(section.line, path, Action::Redirect(start));
                continue;
            }
            if let Some((line, message)) = section.obstacle(self.place.is_https()) {
                self.refuse(line, path, &message);
            }
            for line in section.line.named("redirect") {
                self.redirect_location(line, path);
            }
        }
    }

    /// Other than elsewhere, the target is always the same.
    fn redirect_location(&mut self, line: &'a Directive, path: Option<&Path>) {
        let (is_redirect, words) = split_status(line);
        let ([target], true) = (words, is_redirect) else {
            return self.refuse(line, path, FIXED_ANSWER);
        };
        let Some(path) = path else {
            return self.refuse(line, None, NO_EXPRESSION);
        };
        let target = literal(target);
        match target.and_then(|target| expand(self.place, target, &Found::default())) {
            Ok(target) => self.redirect(line, path, &target),
            Err(message) => self.refuse(line, Some(path), message),
        }
    }

    fn pass(&mut self, pass: &Pass<'a>) {
        let Some(path) = below(pass.path) else {
            return self.refuse(pass.line, None, NO_EXPRESSION);
        };
        if pass.target == "!" {
            return self.exception(pass, &path);
        }
        if self.candidates.covers(&path) {
            return;
        }
        match proxy::upstream(self.context, self.server, pass) {
            Ok(name) => {
                if self.settings.max_body_mib.is_none() {
                    let message = "requests with more than 100 MiB are refused, unless the site \
                                   gets max_body_mib";
                    self.context.notes.add(Differs, pass.line, message);
                }
                self.add(pass.line, &path, Action::Upstream(name));
            }
            Err((line, message)) => self.refuse(line, Some(&path), &message),
        }
    }

    /// `ProxyPass /path !`, so that something else answers there.
    fn exception(&mut self, pass: &Pass<'a>, path: &Path) {
        if pass.path.starts_with("/.well-known/acme-challenge") {
            let message = "3lisx answers the questions of certificate authorities itself";
            return self.not_needed(pass.line, message);
        }
        self.rest(path);
        if !self.candidates.covers(path) {
            let message = "nothing else can answer these requests";
            self.refuse(pass.line, Some(path), message);
        }
    }

    /// What answers the requests that go to no backend.
    fn rest(&mut self, part: &Path) {
        self.redirects(part, |_| true);
        for line in self.server.own_first(&ALIASES) {
            self.alias(line, part);
        }
        if let Some(line) = self.server.last("documentroot") {
            let directory = self.context.directory.join(line.argument(0));
            let directory = directory.display().to_string();
            self.deliver(line, part, &directory, &directory);
        }
    }

    fn alias(&mut self, line: &'a Directive, part: &Path) {
        let source = line.argument(0);
        let path = below(source).filter(|_| !line.name.ends_with("match"));
        let Some(path) = path else {
            return self.refuse(line, None, NO_EXPRESSION);
        };
        let Some(path) = self.open(&path, part) else {
            return;
        };
        let directory = self.context.directory.join(line.argument(1));
        let directory = directory.display().to_string();
        if line.name.contains("script") {
            let content = self.context.content(&directory);
            let is_empty = content.as_ref().as_ref().is_ok_and(Vec::is_empty);
            return match line.name == "scriptalias" && is_empty {
                true => self.not_needed(line, "there are no programs in this directory"),
                false => self.refuse(line, Some(&path), NO_PROGRAMS),
            };
        }
        let Some(outer) = directory.strip_suffix(source) else {
            let message = "the directory must end with the path, because 3lisx appends the whole \
                           path";
            return self.refuse(line, Some(&path), message);
        };
        self.deliver(line, &path, &directory, outer);
    }

    /// Files for a path. 3lisx looks for them in `root`, and visitors can only reach those in
    /// `directory`.
    fn deliver(&mut self, line: &'a Directive, path: &Path, directory: &str, root: &str) {
        if self.candidates.covers(path) {
            return;
        }
        // With one spelling for each directory, sections can be compared with it.
        let directory = &normal(directory);
        let is_above = directory.split('/').any(|part| part == "..");
        if !directory.starts_with('/') || directory.contains("${") || is_above {
            let message = "only fixed directories are possible";
            return self.refuse(line, Some(path), message);
        }
        match files::examine(self.context, self.server, self.place, line, directory) {
            Ok(doubts) => {
                self.doubts.extend(doubts);
                self.add(line, path, Action::Root(normal(&format!("{root}/"))));
            }
            Err((line, message)) => self.refuse(line, Some(path), &message),
        }
    }
}

/// Without needless slashes and dots.
fn normal(directory: &str) -> String {
    let parts: PathBuf = std::path::Path::new(directory).components().collect();
    parts.display().to_string()
}

/// Whether the line is a redirect, and what follows the status.
fn split_status(line: &Directive) -> (bool, &[String]) {
    let words = &line.arguments[..];
    let Some((first, rest)) = words.split_first() else {
        return (false, words);
    };
    match target::status(first) {
        Some(is_redirect) => (is_redirect, rest),
        None => (true, words),
    }
}
