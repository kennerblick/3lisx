//! Puts a Caddyfile with everything that it imports together.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};

use super::lexer::{Token, split};
use crate::{
    Level::Differs,
    budget::{LONGEST_LINE, TOO_LONG},
    directive::Directive,
    disk::Disk,
    note::Notes,
};

const DEEPEST_BLOCK: usize = 32;
const DEEPEST_IMPORT: usize = 16;

/// Snippets that import each other several times could become endless.
const MOST_SETTINGS: usize = 100_000;

/// Gives the value of an environment variable.
pub type Variables<'a> = &'a dyn Fn(&str) -> Option<String>;

#[derive(Default)]
pub struct Caddyfile {
    /// Options for everything.
    pub global: Vec<Directive>,
    /// Their arguments are the addresses.
    pub sites: Vec<Directive>,
    /// Blocks that `invoke` uses.
    pub named_routes: HashMap<String, Directive>,
}

pub struct Reader<'a> {
    pub notes: &'a mut Notes,
    pub variables: Variables<'a>,
    pub disk: Disk<'a>,
    snippets: HashMap<String, Vec<Directive>>,
    settings: usize,
}

/// A file or a snippet that is read, and how far it is from the first file.
#[derive(Clone)]
struct Place {
    directory: PathBuf,
    depth: usize,
}

impl<'a> Reader<'a> {
    pub fn new(notes: &'a mut Notes, variables: Variables<'a>, disk: Disk<'a>) -> Self {
        Self {
            notes,
            variables,
            disk,
            snippets: HashMap::new(),
            settings: 0,
        }
    }

    pub fn read(&mut self, name: &str, text: &str) -> Result<Caddyfile, String> {
        let directory = Path::new(name).parent().unwrap_or(Path::new(""));
        let place = Place {
            directory: directory.to_owned(),
            depth: 0,
        };
        let mut result = Caddyfile::default();
        let lines = self.lines(name, text)?;
        self.add_blocks(lines, &place, &mut result)?;
        Ok(result)
    }

    /// The content of a file as settings. Blocks without a name are the global options.
    fn lines(&mut self, name: &str, text: &str) -> Result<Vec<Directive>, String> {
        let text = self.insert_variables(name, text)?;
        let tokens = split(&text).map_err(|e| format!("{name}:{e}"))?;
        let mut parser = Parser {
            file: name.into(),
            tokens: tokens.into_iter().peekable(),
        };
        let lines = parser.block(0)?;
        self.count(lines.iter().map(size).sum(), name)?;
        Ok(lines)
    }

    fn count(&mut self, settings: usize, name: &str) -> Result<(), String> {
        self.settings += settings;
        match self.settings > MOST_SETTINGS {
            true => Err(format!("{name}: there are too many settings")),
            false => Ok(()),
        }
    }

    /// Replaces `{$NAME}` and `{$NAME:default}` before anything else, as Caddy does.
    fn insert_variables(&mut self, file: &str, text: &str) -> Result<String, String> {
        let mut result = String::new();
        for (number, line) in text.split_inclusive('\n').enumerate() {
            if line.trim_start().starts_with('#') {
                result += line;
                continue;
            }
            let mut rest = line;
            while let Some((before, after)) = rest.split_once("{$") {
                let Some((variable, after)) = after.split_once('}') else {
                    break;
                };
                let (name, default) = match variable.split_once(':') {
                    Some((name, default)) => (name, Some(default)),
                    None => (variable, None),
                };
                let line = number + 1;
                let value = match ((self.variables)(name), default) {
                    (Some(value), _) => value,
                    (None, Some(default)) => {
                        let place = Directive::new(file.into(), line, format!("{{${name}}}"));
                        let message = "this variable is not set here, so its default is used";
                        self.notes.add(Differs, &place, message);
                        default.into()
                    }
                    (None, None) => {
                        return Err(format!(
                            "{file}:{line}: the variable {name} is not set, start the command \
                             with the same variables as Caddy"
                        ));
                    }
                };
                result += before;
                result += &value;
                rest = after;
            }
            result += rest;
        }
        Ok(result)
    }

    /// Adds what is outside of all blocks: options, snippets, named routes and sites.
    fn add_blocks(
        &mut self,
        lines: Vec<Directive>,
        place: &Place,
        result: &mut Caddyfile,
    ) -> Result<(), String> {
        let mut lines = lines.into_iter().peekable();
        while let Some(mut line) = lines.next() {
            if line.name == "import" {
                let imported = self.imported(&line, place)?;
                for (lines, place) in imported {
                    self.add_blocks(lines, &place, result)?;
                }
                continue;
            }
            if let Some(name) = in_parentheses(&line.name) {
                let name = name.to_owned();
                let block = line.block.unwrap_or_default();
                self.snippets.insert(name, block);
                continue;
            }
            if let Some(name) = line.name.strip_prefix('&').and_then(in_parentheses) {
                let name = name.to_owned();
                line.block = Some(self.expand(line.block.unwrap_or_default(), place)?);
                result.named_routes.insert(name, line);
                continue;
            }
            // Addresses go on in the next line after a comma.
            while line.block.is_none() && line.last_word().ends_with(',') {
                let Some(next) = lines.next() else { break };
                line.arguments.push(next.name);
                line.arguments.extend(next.arguments);
                line.block = next.block;
            }
            if line.name.is_empty() {
                let options = line.block.unwrap_or_default();
                result.global.extend(self.expand(options, place)?);
                continue;
            }
            // A single site does not need braces, so the rest of the file belongs to it.
            let block = match line.block.take() {
                Some(block) => block,
                None => lines.by_ref().collect(),
            };
            line.block = Some(self.expand(block, place)?);
            let name = std::mem::take(&mut line.name);
            line.arguments.insert(0, name);
            let addresses = line.arguments.iter().flat_map(|word| word.split(','));
            let addresses = addresses.filter(|address| !address.is_empty());
            line.arguments = addresses.map(str::to_owned).collect();
            line.name = line.arguments.join(", ");
            result.sites.push(line);
        }
        Ok(())
    }

    /// Replaces every `import` in a block.
    fn expand(&mut self, lines: Vec<Directive>, place: &Place) -> Result<Vec<Directive>, String> {
        let mut result = Vec::new();
        for mut line in lines {
            if line.name == "import" {
                for (lines, place) in self.imported(&line, place)? {
                    result.extend(self.expand(lines, &place)?);
                }
                continue;
            }
            if let Some(block) = line.block {
                line.block = Some(self.expand(block, place)?);
            }
            result.push(line);
        }
        Ok(result)
    }

    /// The content of a snippet or of files.
    fn imported(
        &mut self,
        import: &Directive,
        place: &Place,
    ) -> Result<Vec<(Vec<Directive>, Place)>, String> {
        let at = |message: String| format!("{}:{}: {message}", import.file, import.line);
        if place.depth >= DEEPEST_IMPORT {
            return Err(at("too many imports inside each other".into()));
        }
        let name = import.argument(0);
        let depth = place.depth + 1;
        let mut contents = Vec::new();
        if let Some(snippet) = self.snippets.get(name) {
            let place = Place {
                directory: place.directory.clone(),
                depth,
            };
            contents.push((snippet.clone(), place));
        } else {
            let path = place.directory.join(name);
            let paths = match name.contains(['*', '?', '[']) {
                true => self.disk.matching(&path).map_err(at)?,
                false => vec![path],
            };
            for path in paths {
                let name = path.display().to_string();
                let content = self.disk.read(&path).map_err(at)?;
                let lines = self.lines(&name, &content)?;
                let directory = path.parent().unwrap_or(Path::new("")).to_owned();
                contents.push((lines, Place { directory, depth }));
            }
        }
        let arguments = import.arguments.get(1..).unwrap_or_default();
        let mut result = Vec::new();
        for (lines, place) in contents {
            let lines = insert_arguments(lines, arguments, import.children()).map_err(at)?;
            self.count(lines.iter().map(size).sum(), name)?;
            result.push((lines, place));
        }
        Ok(result)
    }
}

fn in_parentheses(text: &str) -> Option<&str> {
    text.strip_prefix('(')?.strip_suffix(')')
}

fn size(line: &Directive) -> usize {
    let words = line.arguments.iter().map(String::len).sum::<usize>();
    1 + words / 32 + line.children().iter().map(size).sum::<usize>()
}

/// Replaces `{args[0]}`, `{args[:]}` and `{block}`.
fn insert_arguments(
    lines: Vec<Directive>,
    arguments: &[String],
    block: &[Directive],
) -> Result<Vec<Directive>, String> {
    let insert = |word: &str| {
        let mut word = word.to_owned();
        for (number, argument) in arguments.iter().enumerate() {
            for place in [format!("{{args[{number}]}}"), format!("{{args.{number}}}")] {
                let length = word.len() + word.matches(&place).count() * argument.len();
                if length > LONGEST_LINE {
                    return Err(TOO_LONG.to_owned());
                }
                word = word.replace(&place, argument);
            }
        }
        Ok(word)
    };
    let mut result = Vec::new();
    for mut line in lines {
        if line.name == "{block}" {
            result.extend_from_slice(block);
            continue;
        }
        line.name = insert(&line.name)?;
        let mut words = Vec::new();
        for word in &line.arguments {
            match word.as_str() {
                "{args[:]}" => words.extend_from_slice(arguments),
                word => words.push(insert(word)?),
            }
        }
        line.arguments = words;
        if let Some(inner) = line.block {
            line.block = Some(insert_arguments(inner, arguments, block)?);
        }
        result.push(line);
    }
    Ok(result)
}

struct Parser {
    file: Arc<str>,
    tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
}

impl Parser {
    /// Every line is a setting, and a brace at its end opens its block.
    fn block(&mut self, depth: usize) -> Result<Vec<Directive>, String> {
        let mut lines = Vec::new();
        while let Some(first) = self.tokens.next() {
            let at = |message: &str| format!("{}:{}: {message}", self.file, first.line);
            if depth > DEEPEST_BLOCK {
                return Err(at("too many blocks inside each other"));
            }
            if first.is("}") {
                return match depth {
                    0 => Err(at("this brace closes nothing")),
                    _ => Ok(lines),
                };
            }
            let mut words = vec![first.clone()];
            while let Some(word) = self.tokens.next_if(|token| !token.is_first) {
                words.push(word);
            }
            let opens = words.last().is_some_and(|word| word.is("{"));
            if opens {
                words.pop();
            }
            if words.iter().any(|word| word.is("{") || word.is("}")) {
                return Err(at("a brace must be at the end of its line"));
            }
            let mut words = words.into_iter().map(|word| word.text);
            let name = words.next().unwrap_or_default();
            let mut line = Directive::new(self.file.clone(), first.line, name);
            line.arguments = words.collect();
            if opens {
                line.block = Some(self.block(depth + 1)?);
            }
            lines.push(line);
        }
        match depth {
            0 => Ok(lines),
            _ => Err(format!("{}: a block is not closed", self.file)),
        }
    }
}
