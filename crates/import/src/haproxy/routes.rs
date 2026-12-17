//! Follows the requests for a host until something answers them.

use std::{collections::HashMap, rc::Rc};

use super::{
    Context, Place,
    proxy::Proxy,
    servers,
    steps::{self, Step, Steps, What},
};
use crate::{
    Level::{Differs, LeftOut},
    arrange::{Answer, Candidates, Settings, arrange},
    directive::Directive,
    route::{Action, Path},
};

/// Configurations that need more than this are not followed to the end.
const MOST_STEPS: usize = 10_000;
const DEEPEST: usize = 50;

const CAPITALS: &str = "3lisx distinguishes capitals and small letters in paths";
const UNKNOWN_CONDITION: &str = "only conditions for the host, the path and HTTPS are possible";

struct Walk<'c, 'a> {
    context: &'c mut Context<'a>,
    proxies: &'a [Proxy<'a>],
    place: &'c Place<'a>,
    candidates: Candidates<'a>,
    /// Those of backends by their numbers.
    backends: HashMap<usize, Rc<Steps<'a>>>,
    steps_left: usize,
}

/// Some requests on their way.
#[derive(Clone)]
struct Area<'a> {
    path: Path,
    depth: usize,
    /// The line that has sent them to the current proxy.
    origin: &'a Directive,
}

/// What 3lisx does for a host of a proxy.
pub fn convert<'a>(
    context: &mut Context<'a>,
    proxies: &'a [Proxy<'a>],
    place: &Place<'a>,
) -> Answer {
    let proxy = &proxies[place.proxy];
    let steps = steps::collect(context, proxies, proxy, place, true);
    let mut walk = Walk {
        context,
        proxies,
        place,
        candidates: Candidates::default(),
        backends: HashMap::new(),
        steps_left: MOST_STEPS,
    };
    let area = Area {
        path: Path::everything(),
        depth: 0,
        origin: proxy.section,
    };
    walk.follow(&steps, 0, place.proxy, &area);
    let candidates = walk.candidates.0;
    arrange(&mut context.notes, &place.host, &candidates)
}

impl<'a> Walk<'_, 'a> {
    /// From the step with the number `first`. `proxy` is where the steps come from.
    fn follow(&mut self, steps: &Steps<'a>, first: usize, proxy: usize, area: &Area<'a>) {
        for (number, step) in steps.list.iter().enumerate().skip(first) {
            if self.candidates.covers(&area.path) {
                return;
            }
            let Some(path) = area.path.and(&step.term.path) else {
                continue;
            };
            if self.candidates.covers(path) {
                continue;
            }
            let area = Area {
                path: path.clone(),
                depth: area.depth + 1,
                origin: area.origin,
            };
            if self.steps_left == 0 || area.depth > DEEPEST {
                let message = "there are too many combinations of conditions for the import";
                self.context.notes.add(LeftOut, step.line, message);
                return self.leave_out(step.line, &Path::everything(), true);
            }
            self.steps_left -= 1;
            if step.term.is_partial {
                let is_about_capitals = step.term.is_about_capitals;
                if is_about_capitals && !self.can_refuse(steps, &step.what) {
                    self.context.notes.add(Differs, step.line, CAPITALS);
                    continue;
                }
                let message = match &step.what {
                    What::Refuse(message) => message,
                    _ if is_about_capitals => CAPITALS,
                    _ => UNKNOWN_CONDITION,
                };
                self.context.notes.add(LeftOut, step.line, message);
                self.leave_out(step.line, &area.path, true);
                continue;
            }
            for except in &step.term.except {
                let Some(path) = area.path.and(except) else {
                    continue;
                };
                let mut inner = area.clone();
                inner.path = path.clone();
                self.follow(steps, number + 1, proxy, &inner);
                self.nothing_else(step.line, &inner);
            }
            self.take(steps, step, proxy, &area);
        }
    }

    fn take(&mut self, steps: &Steps<'a>, step: &Step<'a>, proxy: usize, area: &Area<'a>) {
        let line = step.line;
        let (line, action, settings) = match &step.what {
            What::Refuse(message) => {
                self.context.notes.add(LeftOut, line, message);
                return self.leave_out(line, &area.path, false);
            }
            What::Allow => {
                self.follow(steps, steps.after_rules, proxy, area);
                return self.nothing_else(line, area);
            }
            &What::Backend(number) => {
                let steps = self.backend(number, &steps.settings);
                let mut area = area.clone();
                area.origin = line;
                self.follow(&steps, 0, number, &area);
                return self.nothing_else(line, &area);
            }
            What::Redirect(target) => (line, Action::Redirect(target.clone()), None),
            What::Servers => match servers::upstream(self.context, &self.proxies[proxy]) {
                Ok(name) => {
                    let message = "requests with more than 100 MiB are refused, unless the site \
                                   gets max_body_mib";
                    self.context.notes.add(Differs, area.origin, message);
                    let settings = Some(steps.settings.clone());
                    (area.origin, Action::Upstream(name), settings)
                }
                Err((line, message)) => {
                    self.context.notes.add(LeftOut, line, message);
                    return self.leave_out(area.origin, &area.path, false);
                }
            },
        };
        let result = Some((action, settings.unwrap_or_default()));
        let notes = &mut self.context.notes;
        self.candidates.add(notes, line, &area.path, false, result);
    }

    /// Whether requests could be closed there, so that nothing else may answer them.
    fn can_refuse(&mut self, steps: &Steps<'a>, what: &What) -> bool {
        match what {
            What::Refuse(_) | What::Allow => true,
            What::Redirect(_) | What::Servers => false,
            &What::Backend(number) => {
                let steps = self.backend(number, &steps.settings);
                let mut steps = steps.list.iter();
                steps.any(|step| matches!(step.what, What::Refuse(_)))
            }
        }
    }

    fn backend(&mut self, number: usize, settings: &Settings) -> Rc<Steps<'a>> {
        if let Some(steps) = self.backends.get(&number) {
            return steps.clone();
        }
        self.context.used.insert(number);
        let proxy = &self.proxies[number];
        let mut steps = steps::collect(self.context, self.proxies, proxy, self.place, false);
        // Responses pass the frontend last.
        for (name, value) in &settings.headers {
            steps.settings.set_header(name, value);
        }
        let steps = Rc::new(steps);
        self.backends.insert(number, steps.clone());
        steps
    }

    /// HAProxy answers with status 503 if no step has fitted.
    fn nothing_else(&mut self, line: &'a Directive, area: &Area<'a>) {
        if !self.candidates.covers(&area.path) {
            self.leave_out(line, &area.path, false);
        }
    }

    fn leave_out(&mut self, line: &'a Directive, path: &Path, is_partial: bool) {
        let notes = &mut self.context.notes;
        self.candidates.add(notes, line, path, is_partial, None);
    }
}
