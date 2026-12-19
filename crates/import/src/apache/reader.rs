//! Puts all files together, and decides which conditional sections Apache uses.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{self, Path, PathBuf},
};

use super::parser::{Line, MOST_LINES, parse, words};
use crate::{
    Level::NotNeeded,
    budget::{LONGEST_LINE, Meter, TOO_LONG, TOO_MANY},
    directive::Directive,
    disk::Disk,
    note::Notes,
};

const DEEPEST_INCLUDE: usize = 16;

/// Part of every usual build, so nobody loads them.
const BUILT_IN: &str = "core http_core mod_log_config mod_logio mod_so mod_systemd mod_unixd \
                        mod_version mod_watchdog";

/// All releases of the last years. Nothing is said about the third number.
const VERSION: [u32; 2] = [2, 4];

/// Gives the value of an environment variable.
pub type Variables<'a> = &'a dyn Fn(&str) -> Option<String>;

pub struct Reader<'a> {
    pub notes: &'a mut Notes,
    pub variables: Variables<'a>,
    pub disk: Disk<'a>,
    /// Relative names of files start here.
    pub directory: PathBuf,
    /// Why no site must become active without somebody looking at it.
    pub doubts: Vec<String>,
    defined: BTreeMap<String, String>,
    /// Names that the files define somewhere, even if Apache does not get there.
    mentioned: BTreeSet<String>,
    modules: BTreeSet<String>,
    lines: usize,
    meter: Meter,
}

impl<'a> Reader<'a> {
    pub fn new(
        notes: &'a mut Notes,
        variables: Variables<'a>,
        disk: Disk<'a>,
        directory: PathBuf,
    ) -> Self {
        Self {
            notes,
            variables,
            disk,
            directory,
            doubts: Vec::new(),
            defined: BTreeMap::new(),
            mentioned: BTreeSet::new(),
            modules: BTreeSet::new(),
            lines: 0,
            meter: Meter::default(),
        }
    }

    pub fn read(&mut self, name: &str, text: &str) -> Result<Vec<Directive>, String> {
        let lines = parse(name, text)?;
        self.mention(&lines);
        let mut result = Vec::new();
        self.add(lines, 0, &mut result)?;
        Ok(result)
    }

    fn mention(&mut self, lines: &[Line]) {
        for line in lines {
            if line.name == "define" {
                self.mentioned.extend(words(&line.text).into_iter().next());
            }
            self.mention(line.block.as_deref().unwrap_or_default());
        }
    }

    fn add(
        &mut self,
        lines: Vec<Line>,
        depth: usize,
        result: &mut Vec<Directive>,
    ) -> Result<(), String> {
        for line in lines {
            self.lines += 1;
            let at = |message: String| format!("{}:{}: {message}", line.file, line.number);
            if self.lines > MOST_LINES {
                return Err(at(TOO_MANY.into()));
            }
            let text = self.insert_variables(&line.text).map_err(at)?;
            let mut directive = Directive::new(line.file.clone(), line.number, line.name.clone());
            directive.arguments = words(&text);
            let counted = self.meter.add(directive.arguments.len(), text.len());
            counted.map_err(at)?;
            let value = directive.argument(0).to_owned();
            match directive.name.as_str() {
                "<ifmodule>" | "<ifdefine>" | "<ifversion>" | "<iffile>" => {
                    if self.is_used(&directive) {
                        self.add(line.block.unwrap_or_default(), depth, result)?;
                    }
                    continue;
                }
                "include" | "includeoptional" => {
                    if depth == DEEPEST_INCLUDE {
                        return Err(at("too many files include each other".into()));
                    }
                    for (name, content) in self.included(&directive).map_err(at)? {
                        let lines = parse(&name, &content)?;
                        self.mention(&lines);
                        self.add(lines, depth + 1, result)?;
                    }
                    continue;
                }
                "define" => {
                    let content = directive.argument(1).to_owned();
                    self.defined.insert(value, content);
                    continue;
                }
                "undefine" => {
                    self.defined.remove(&value);
                    continue;
                }
                "loadmodule" => {
                    self.load(&value, directive.argument(1));
                    continue;
                }
                "serverroot" => {
                    self.directory = self.directory.join(value);
                    continue;
                }
                _ => {}
            }
            if let Some(block) = line.block {
                let mut inner = Vec::new();
                self.add(block, depth, &mut inner)?;
                directive.block = Some(inner);
            }
            result.push(directive);
        }
        Ok(())
    }

    /// Replaces `${NAME}`. As in Apache, unknown names stay as they are.
    fn insert_variables(&self, text: &str) -> Result<String, String> {
        let mut result = String::new();
        let mut rest = text;
        while let Some((before, after)) = rest.split_once("${") {
            result += before;
            let Some((name, after)) = after.split_once('}') else {
                rest = &rest[before.len()..];
                break;
            };
            let defined = self.defined.get(name).cloned();
            match defined.or_else(|| (self.variables)(name)) {
                Some(value) => result += &value,
                None => result += &format!("${{{name}}}"),
            }
            rest = after;
            if result.len() > LONGEST_LINE {
                return Err(TOO_LONG.into());
            }
        }
        Ok(result + rest)
    }

    fn load(&mut self, name: &str, file: &str) {
        self.modules.insert(name.into());
        let file = Path::new(file).file_stem().unwrap_or_default();
        let source = file.to_string_lossy().replace("libphp", "mod_php");
        // `mod_php8.c` is in `libphp8.3.so`.
        let source = source.split('.').next().unwrap_or_default();
        self.modules.insert(format!("{source}.c"));
        self.modules
            .insert(format!("{}.c", source.trim_end_matches(char::is_numeric)));
    }

    /// Whether Apache uses the content of a section with a condition.
    fn is_used(&mut self, section: &Directive) -> bool {
        let condition = section.arguments.join(" ");
        let (is_wanted, name) = match condition.strip_prefix('!') {
            Some(name) => (false, name.trim_start()),
            None => (true, &*condition),
        };
        let (is_true, message) = match section.name.as_str() {
            "<ifmodule>" => {
                let message = format!("the module {name} is not loaded");
                (self.has_module(name), message)
            }
            "<ifdefine>" => {
                let is_defined = self.defined.contains_key(name);
                if !is_defined && !self.mentioned.contains(name) {
                    let message = format!(
                        "{name} is not defined in these files, but Apache could get it when it \
                         starts"
                    );
                    self.doubts.push(self.notes.doubt(section, &message));
                }
                (is_defined, format!("{name} is not defined"))
            }
            "<iffile>" => {
                let path = self.directory.join(name).display().to_string();
                (self.disk.has(&path), format!("{path} does not exist"))
            }
            _ => match is_version(name) {
                Some(is_true) => (is_true, "this is for another version".into()),
                None => {
                    let message = "3lisx does not know the exact version of Apache";
                    self.doubts.push(self.notes.doubt(section, message));
                    return false;
                }
            },
        };
        let is_used = is_true == is_wanted;
        if !is_used && is_wanted {
            let message = format!("{message}, so Apache ignores this");
            self.notes.add(NotNeeded, section, message);
        }
        is_used
    }

    fn has_module(&self, name: &str) -> bool {
        // Without any module that is loaded, all of them are part of the program.
        let is_built_in = |known: &str| {
            name.strip_suffix(".c") == Some(known)
                || known
                    .strip_prefix("mod_")
                    .is_some_and(|known| name == format!("{known}_module"))
        };
        self.modules.is_empty()
            || self.modules.contains(name)
            || BUILT_IN.split(' ').any(is_built_in)
    }

    fn included(&mut self, include: &Directive) -> Result<Vec<(String, String)>, String> {
        let name = include.argument(0);
        if let Some((_, variable)) = name.split_once("${") {
            let variable = variable.split('}').next().unwrap_or_default();
            return Err(format!(
                "the variable {variable} is not set, start the command with the same variables \
                 as Apache, on Debian those in envvars"
            ));
        }
        let path = path::absolute(self.directory.join(name)).map_err(|e| e.to_string())?;
        let files = self.disk.included(&path)?;
        if files.is_empty() {
            if include.name == "include" && !name.contains(['*', '?', '[']) {
                return Err(format!("cannot read {}", path.display()));
            }
            let message = "there are no such files";
            self.notes.add(NotNeeded, include, message);
        }
        let read = |name: String| {
            let content = self.disk.read(Path::new(&name))?;
            Ok((name, content))
        };
        files.into_iter().map(read).collect()
    }
}

/// `None` if it depends on the third number or is no comparison.
fn is_version(condition: &str) -> Option<bool> {
    let (operator, version) = condition.split_once(' ').unwrap_or(("=", condition));
    let numbers: Result<Vec<u32>, _> = version.trim().split('.').map(str::parse).collect();
    let numbers = numbers
        .ok()
        .filter(|numbers| (1..=3).contains(&numbers.len()))?;
    let length = numbers.len().min(2);
    let own = &VERSION[..length];
    let wanted = &numbers[..length];
    if numbers.len() == 3 && own == wanted {
        return None;
    }
    Some(match operator {
        "=" | "==" => own == wanted,
        ">" => own > wanted,
        ">=" => own >= wanted,
        "<" => own < wanted,
        "<=" => own <= wanted,
        _ => return None,
    })
}
