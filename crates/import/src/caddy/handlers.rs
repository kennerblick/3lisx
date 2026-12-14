//! Follows the directives of a site in the order in which Caddy uses them, and finds out
//! who answers which requests.

use std::{ptr, slice::from_ref};

use super::{
    Context, Place, files, headers, known,
    matcher::{self, Part},
    order, proxy, redirect,
};
use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    arrange::{Answer, Candidate, Settings, arrange, covering},
    directive::Directive,
    route::{ALWAYS_TEMPORARY, Action},
    units::bytes,
};

const DEEPEST_INVOKE: usize = 16;

/// Routes that invoke each other several times could become endless.
const MOST_STEPS: usize = 10_000;

const ORIGINAL: &str = "3lisx always uses the original path and method";
const CONDITIONS: &str = "only conditions for hosts and fixed paths are possible";

/// What counts for the directives of a block.
#[derive(Clone)]
pub struct Scope<'a> {
    part: Part,
    settings: Settings,
    /// Directories for files, the first one that fits counts.
    pub roots: Vec<(Part, &'a Directive)>,
    /// How many of them belong to this block.
    own_roots: usize,
    has_fallback: bool,
    /// What `handle_path` removes from the path.
    pub stripped: Option<String>,
    /// Matchers with a name.
    definitions: Vec<&'a Directive>,
}

struct Walk<'c, 'a> {
    context: &'c mut Context<'a>,
    place: &'c Place<'a>,
    candidates: Vec<Candidate<'a, Directive>>,
    depth: usize,
    steps: usize,
}

/// What 3lisx does for a host of a site.
pub fn convert<'a>(context: &mut Context<'a>, place: &Place<'a>) -> Answer {
    let mut walk = Walk {
        context,
        place,
        candidates: Vec::new(),
        depth: 0,
        steps: 0,
    };
    let scope = Scope {
        part: Part::everything(),
        settings: Settings::default(),
        roots: Vec::new(),
        own_roots: 0,
        has_fallback: false,
        stripped: None,
        definitions: Vec::new(),
    };
    let lines = place.site.children().iter();
    // Both are looked at elsewhere, because they do not answer requests.
    let lines = lines.filter(|line| !["bind", "tls"].contains(&line.name.as_str()));
    walk.block(lines.collect(), scope, true);
    let candidates = walk.candidates;
    arrange(&mut context.notes, &place.host, &candidates)
}

impl<'a> Walk<'_, 'a> {
    fn block(&mut self, lines: Vec<&'a Directive>, mut scope: Scope<'a>, is_sorted: bool) {
        let is_definition = |line: &&Directive| line.name.starts_with('@');
        let (mut definitions, mut lines): (Vec<_>, Vec<_>) =
            lines.into_iter().partition(is_definition);
        definitions.append(&mut scope.definitions);
        scope.definitions = definitions;
        scope.own_roots = 0;
        if is_sorted {
            order::sort(&mut lines, &scope.definitions);
        }
        for line in lines {
            self.line(line, &mut scope);
        }
    }

    fn line(&mut self, line: &'a Directive, scope: &mut Scope<'a>) {
        let (matcher, arguments) = match line.name.as_str() {
            "try_files" => (None, &line.arguments[..]),
            // A single word is the directory.
            "root" if line.arguments.len() == 1 => (None, &line.arguments[..]),
            _ => matcher::split(&line.arguments),
        };
        let parts = self.parts(matcher, scope);
        if parts.is_empty() {
            return;
        }
        self.steps += 1;
        if self.steps > MOST_STEPS {
            return self.refuse(line, &parts, "the site has too many directives");
        }
        match line.name.as_str() {
            "header" | "request_body" if parts[..] != [scope.part.clone()] => {
                let message = "only possible for a whole site, so it is missing here";
                self.context.notes.add(Differs, line, message);
            }
            "header" => {
                headers::apply(
                    &mut self.context.notes,
                    line,
                    arguments,
                    &mut scope.settings,
                );
            }
            "request_body" => {
                if let Err(message) = self.limit_body(line, scope) {
                    self.refuse(line, &parts, message);
                }
            }
            "root" => {
                for part in parts {
                    scope.roots.insert(scope.own_roots, (part, line));
                    scope.own_roots += 1;
                }
            }
            "try_files" if files::is_usual_fallback(arguments) => {
                let message = "missing files lead to status 404, nothing else takes their place";
                self.context.notes.add(Differs, line, message);
                scope.has_fallback = true;
            }
            "try_files" => {
                let message = "only files with the requested name can be delivered";
                self.refuse(line, &parts, message);
            }
            "basic_auth" | "basicauth" | "forward_auth" => {
                let message = "3lisx cannot keep visitors out, so what this protects is left out";
                self.refuse(line, &parts, message);
            }
            "request_header" => match proxy::header_for_backend(line) {
                Ok(None) => {}
                Ok(Some(message)) => self.context.notes.add(Differs, line, message),
                Err(message) => self.refuse(line, &parts, message),
            },
            "method" | "rewrite" | "uri" => self.refuse(line, &parts, ORIGINAL),
            "respond" | "error" | "abort" => {
                self.refuse(line, &parts, "a fixed answer is not possible");
            }
            "php_fastcgi" => self.refuse(line, &parts, proxy::ONLY_HTTP),
            "redir" => self.redirect(line, arguments, &parts, scope),
            "reverse_proxy" => self.proxy(line, arguments, &parts, scope),
            "file_server" => self.files(line, arguments, &parts, scope),
            "handle" | "handle_path" | "route" | "invoke" => {
                for part in parts {
                    self.inner(line, matcher, arguments, &part, scope);
                }
            }
            name => match known::find("site", name) {
                Ok((level, message)) => self.context.notes.add(level, line, message),
                Err(message) => self.refuse(line, &parts, message),
            },
        }
    }

    /// The requests of the block that fit the matcher.
    fn parts(&self, matcher: Option<&str>, scope: &Scope) -> Vec<Part> {
        if scope.stripped.is_some() && matcher.is_some_and(|matcher| matcher != "*") {
            // It would see another path.
            return vec![Part {
                is_partial: true,
                ..scope.part.clone()
            }];
        }
        let parts = matcher::parts(self.place, matcher, &scope.definitions);
        let parts = parts.iter().filter_map(|part| part.and(&scope.part));
        parts.collect()
    }

    /// 3lisx cannot do what happens with these requests.
    fn refuse(&mut self, line: &'a Directive, parts: &[Part], message: &str) {
        self.context.notes.add(LeftOut, line, message);
        for part in parts {
            self.add(line, part, None);
        }
    }

    fn answer(
        &mut self,
        line: &'a Directive,
        parts: &[Part],
        action: &Action,
        settings: &Settings,
    ) {
        for part in parts {
            if part.is_partial {
                self.refuse(line, from_ref(part), CONDITIONS);
            } else {
                self.add(line, part, Some((action.clone(), settings.clone())));
            }
        }
    }

    fn add(&mut self, line: &'a Directive, part: &Part, result: Option<(Action, Settings)>) {
        if let Some(first) = covering(&self.candidates, &part.path) {
            if !ptr::eq(first.place, line) {
                let message = format!("{} always comes first", first.name);
                self.context.notes.add(NotNeeded, line, message);
            }
            return;
        }
        let number = i64::try_from(self.candidates.len()).unwrap_or(i64::MAX);
        self.candidates.push(Candidate {
            place: line,
            name: format!("{} in line {}", line.name, line.line),
            path: part.path.clone(),
            is_partial: part.is_partial,
            priority: -number,
            result,
        });
    }

    fn limit_body(&mut self, line: &Directive, scope: &mut Scope) -> Result<(), &'static str> {
        for inner in line.children() {
            if inner.name != "max_size" {
                return Err(known::UNKNOWN);
            }
            let bytes = bytes(inner.argument(0)).ok_or("this is not a size")?;
            if bytes % (1 << 20) != 0 {
                let message = "rounded up to whole MiB";
                self.context.notes.add(Differs, inner, message);
            }
            let mib = u32::try_from(bytes.div_ceil(1 << 20)).unwrap_or(u32::MAX);
            scope.settings.max_body_mib = Some(mib.max(1));
        }
        Ok(())
    }

    fn redirect(
        &mut self,
        line: &'a Directive,
        arguments: &[String],
        parts: &[Part],
        scope: &Scope,
    ) {
        match redirect::target(self.place, arguments) {
            Ok(target) if scope.stripped.is_some() && target.contains("{uri}") => {
                self.refuse(line, parts, ORIGINAL);
            }
            Ok(target) => {
                self.context.notes.add(Differs, line, ALWAYS_TEMPORARY);
                self.answer(line, parts, &Action::Redirect(target), &scope.settings);
            }
            Err(message) => self.refuse(line, parts, message),
        }
    }

    fn proxy(
        &mut self,
        line: &'a Directive,
        arguments: &'a [String],
        parts: &[Part],
        scope: &Scope<'a>,
    ) {
        if scope.stripped.is_some() || scope.has_fallback {
            return self.refuse(line, parts, ORIGINAL);
        }
        let mut settings = scope.settings.clone();
        let Context {
            notes, upstreams, ..
        } = &mut *self.context;
        let first_note = notes.count();
        match proxy::convert(notes, upstreams, line, arguments, &mut settings) {
            Ok(name) => self.answer(line, parts, &Action::Upstream(name), &settings),
            Err((inner, message)) => {
                notes.only_left_out_since(first_note);
                self.refuse(inner, parts, &message);
            }
        }
    }

    fn files(
        &mut self,
        line: &'a Directive,
        arguments: &[String],
        parts: &[Part],
        scope: &Scope<'a>,
    ) {
        let roots = match files::roots(&mut self.context.notes, line, arguments, scope) {
            Ok(roots) => roots,
            Err((inner, message)) => return self.refuse(inner, parts, &message),
        };
        for part in parts {
            for (part_of_root, root) in &roots {
                let Some(part) = part.and(part_of_root) else {
                    continue;
                };
                match files::directory(root, scope.stripped.as_deref()) {
                    Ok(directory) => {
                        let action = Action::Root(directory);
                        self.answer(line, &[part], &action, &scope.settings);
                    }
                    Err(message) => self.refuse(root, &[part], message),
                }
            }
            if covering(&self.candidates, &part.path).is_none() {
                let message = "there is no usable directory for its files";
                self.refuse(line, from_ref(part), message);
            }
        }
    }

    /// A block with its own directives.
    fn inner(
        &mut self,
        line: &'a Directive,
        matcher: Option<&str>,
        arguments: &[String],
        part: &Part,
        scope: &Scope<'a>,
    ) {
        if part.is_partial {
            return self.refuse(line, from_ref(part), CONDITIONS);
        }
        let mut scope = scope.clone();
        scope.part = part.clone();
        let mut block = line;
        if line.name == "invoke" {
            let name = arguments.first().map_or("", String::as_str);
            match self.context.named_routes.get(name) {
                Some(route) if self.depth < DEEPEST_INVOKE => block = route,
                _ => return self.refuse(line, from_ref(part), "there is no such route"),
            }
        }
        if line.name == "handle_path" {
            let Some(path) = matcher.filter(|path| path.starts_with('/')) else {
                return self.refuse(line, from_ref(part), known::UNKNOWN);
            };
            let path = path.trim_end_matches('*').trim_end_matches('/');
            scope.stripped = Some(path.into());
        }
        let is_group = line.name.starts_with("handle");
        self.depth += 1;
        self.block(block.children().iter().collect(), scope, is_group);
        self.depth -= 1;
        // Other groups do not get what this one leaves.
        if is_group && covering(&self.candidates, &part.path).is_none() {
            let message = "some of its requests do not get an answer from it";
            self.refuse(line, from_ref(part), message);
        }
    }
}
