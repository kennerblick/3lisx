//! `if` and `unless` with everything behind them.

use std::{collections::HashMap, rc::Rc};

use super::{
    Context, Place,
    criterion::{Criterion, Truth},
};
use crate::{directive::Directive, route::Path};

/// More combinations than this are not followed.
const MOST_TERMS: usize = 1000;

/// Those of `acl` by their names. One of them has to be true.
pub type Acls<'a> = HashMap<&'a str, Rc<Vec<Criterion>>>;

/// Requests for which a condition is true.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Term {
    pub path: Path,
    pub except: Vec<Path>,
    /// It also depends on something that the import cannot check.
    pub is_partial: bool,
    /// All that the import cannot check is whether a path is written in capitals.
    pub is_about_capitals: bool,
}

impl Term {
    pub fn always() -> Self {
        Self {
            path: Path::everything(),
            except: Vec::new(),
            is_partial: false,
            is_about_capitals: true,
        }
    }

    pub fn unknown() -> Self {
        Self {
            is_partial: true,
            is_about_capitals: false,
            ..Self::always()
        }
    }

    /// `None` if there are no such requests.
    fn and(&self, other: &Self) -> Option<Self> {
        let path = self.path.and(&other.path)?.clone();
        let except = self.except.iter().chain(&other.except);
        let except: Vec<Path> = except.filter(|e| path.and(e).is_some()).cloned().collect();
        let is_empty = except.iter().any(|except| except.contains(&path));
        (!is_empty).then_some(Self {
            path,
            except,
            is_partial: self.is_partial || other.is_partial,
            is_about_capitals: self.is_about_capitals && other.is_about_capitals,
        })
    }
}

#[derive(Debug)]
struct Literal {
    is_negated: bool,
    criteria: Rc<Vec<Criterion>>,
}

impl Literal {
    fn terms(&self, place: &Place, is_wanted: bool) -> Vec<Term> {
        let truths = self.criteria.iter();
        let truths = truths.map(|criterion| criterion.truth(place));
        match self.is_negated == is_wanted {
            true => none(truths),
            false => truths.flat_map(terms).collect(),
        }
    }
}

fn terms(truth: Truth) -> Vec<Term> {
    match truth {
        Truth::Never => Vec::new(),
        Truth::Always => vec![Term::always()],
        Truth::Unknown => vec![Term::unknown()],
        Truth::At {
            paths,
            ignores_case,
        } => {
            let terms = paths.iter().map(|path| Term {
                path: path.clone(),
                ..Term::always()
            });
            let capitals = ignores_case.then(|| Term {
                is_partial: true,
                ..Term::always()
            });
            terms.chain(capitals).collect()
        }
    }
}

/// Requests for which nothing of this is true.
fn none<'a>(truths: impl Iterator<Item = Truth<'a>>) -> Vec<Term> {
    let mut term = Term::always();
    for truth in truths {
        match truth {
            Truth::Never => {}
            Truth::Always => return Vec::new(),
            Truth::Unknown => {
                term = Term {
                    except: term.except,
                    ..Term::unknown()
                }
            }
            Truth::At {
                paths,
                ignores_case,
            } => {
                term.except.extend(paths.iter().cloned());
                if ignores_case {
                    term = Term {
                        except: term.except,
                        ..Term::unknown()
                    };
                }
            }
        }
    }
    Vec::from_iter(term.and(&Term::always()))
}

/// Requests that fit a term of each list.
fn all(lists: impl Iterator<Item = Vec<Term>>) -> Vec<Term> {
    let mut result = vec![Term::always()];
    for list in lists {
        if result.len() * list.len() > MOST_TERMS {
            return vec![Term::unknown()];
        }
        let pairs = result.iter().flat_map(|one| {
            let others = list.iter();
            others.filter_map(|other| one.and(other))
        });
        result = pairs.collect();
    }
    result
}

#[derive(Debug)]
pub struct Condition {
    is_unless: bool,
    /// All literals of a group have to be true, and one of the groups. `None` if it is not
    /// understood.
    groups: Option<Vec<Vec<Literal>>>,
}

impl Condition {
    pub fn read(context: &mut Context, line: &Directive, words: &[String], acls: &Acls) -> Self {
        let Some((keyword, words)) = words.split_first() else {
            return Self {
                is_unless: false,
                groups: Some(vec![Vec::new()]),
            };
        };
        Self {
            is_unless: keyword == "unless",
            groups: groups(context, line, words, acls),
        }
    }

    pub fn terms(&self, place: &Place) -> Vec<Term> {
        let Some(groups) = &self.groups else {
            return vec![Term::unknown()];
        };
        let groups = groups.iter().map(|group| {
            let literals = group.iter();
            let lists = literals.map(|literal| literal.terms(place, !self.is_unless));
            lists.collect::<Vec<_>>()
        });
        match self.is_unless {
            true => all(groups.map(|lists| lists.concat())),
            false => groups.flat_map(|lists| all(lists.into_iter())).collect(),
        }
    }

    pub fn hosts(&self) -> Vec<String> {
        let literals = self.groups.iter().flatten().flatten();
        let criteria = literals.flat_map(|literal| literal.criteria.iter());
        criteria.flat_map(Criterion::hosts).collect()
    }

    pub fn has_unnamed_hosts(&self) -> bool {
        let mut literals = self.groups.iter().flatten().flatten();
        literals.any(|literal| literal.criteria.iter().any(Criterion::has_unnamed_hosts))
    }
}

fn groups(
    context: &mut Context,
    line: &Directive,
    words: &[String],
    acls: &Acls,
) -> Option<Vec<Vec<Literal>>> {
    let mut groups = vec![Vec::new()];
    let mut is_negated = false;
    let mut words = words.iter();
    while let Some(word) = words.next() {
        if word == "or" || word == "||" {
            groups.push(Vec::new());
            continue;
        }
        let name = word.trim_start_matches('!');
        is_negated ^= (word.len() - name.len()) % 2 == 1;
        if name.is_empty() {
            continue;
        }
        let criteria = if name == "{" {
            let inner = words.by_ref().take_while(|word| *word != "}");
            let inner: Vec<String> = inner.cloned().collect();
            Rc::new(vec![Criterion::read(context, line, &inner)])
        } else if let Some(criteria) = acls.get(name) {
            criteria.clone()
        } else {
            Rc::new(vec![Criterion::predefined(name)])
        };
        let literal = Literal {
            is_negated,
            criteria,
        };
        groups.last_mut()?.push(literal);
        is_negated = false;
    }
    let is_complete = !is_negated && groups.iter().all(|group| !group.is_empty());
    is_complete.then_some(groups)
}
