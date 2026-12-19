use std::{cell::Cell, collections::HashSet, sync::Arc};

use crate::note::Place;

pub const DEEPEST: usize = 64;
/// Every setting contains the names of those around it.
const LONGEST_PATH: usize = 4096;

/// A setting of Traefik, whether it comes from YAML, TOML, a label or an argument.
#[derive(Debug, Clone)]
pub struct Node {
    pub value: Value,
    file: Arc<str>,
    line: usize,
    /// The names of all settings around it and its own.
    path: String,
    is_used: Cell<bool>,
}

#[derive(Debug, Clone)]
pub enum Value {
    /// Also numbers and truth values.
    Text(String),
    List(Vec<Node>),
    Map(Vec<(String, Node)>),
}

impl Place for Node {
    fn file(&self) -> &Arc<str> {
        &self.file
    }

    fn line(&self) -> usize {
        self.line
    }

    fn setting(&self) -> &str {
        &self.path
    }
}

impl Node {
    pub fn new(file: &Arc<str>, line: usize, value: Value) -> Self {
        Self {
            value,
            file: file.clone(),
            line,
            path: String::new(),
            is_used: Cell::new(false),
        }
    }

    /// Another value at the same place.
    pub fn with(&self, value: Value) -> Self {
        Self::new(&self.file, self.line, value)
    }

    /// Gives everything below its path. Must happen once for each tree.
    pub fn name(&mut self, path: String) -> Result<(), String> {
        self.name_at(path, 0)
    }

    /// Adds a setting of a label, `names` are those around it and its own.
    pub fn insert(&mut self, names: &[&str], setting: Self) {
        let Some((name, inner)) = names.split_first() else {
            // With `tls=true` and `tls.options=x`, the second one says more.
            if !matches!(self.value, Value::Map(_)) || setting.text() != Some("true") {
                *self = setting;
            }
            return;
        };
        if !matches!(self.value, Value::Map(_)) {
            self.value = Value::Map(Vec::new());
        }
        let Value::Map(entries) = &mut self.value else {
            return;
        };
        let position = entries.iter().position(|(known, _)| known == name);
        let position = position.unwrap_or_else(|| {
            let empty = Self::new(&setting.file, setting.line, Value::Text(String::new()));
            entries.push(((*name).to_owned(), empty));
            entries.len() - 1
        });
        entries[position].1.insert(inner, setting);
    }

    fn name_at(&mut self, path: String, depth: usize) -> Result<(), String> {
        if depth > DEEPEST {
            return Err(self.problem("too many settings inside each other"));
        }
        if path.len() > LONGEST_PATH {
            return Err(self.problem("the name of this setting is too long"));
        }
        self.path = path;
        let inside = |name: &str| match self.path.as_str() {
            "" | "--" => format!("{}{name}", self.path),
            path if name.starts_with('[') => format!("{path}{name}"),
            path => format!("{path}.{name}"),
        };
        match &mut self.value {
            Value::Text(_) => {}
            Value::List(items) => {
                for (number, item) in items.iter_mut().enumerate() {
                    item.name_at(inside(&format!("[{number}]")), depth + 1)?;
                }
            }
            Value::Map(entries) => {
                for (name, node) in entries {
                    node.name_at(inside(name), depth + 1)?;
                }
            }
        }
        Ok(())
    }

    /// Two names that differ in capitals only are the same setting, so one would be ignored.
    pub fn check_names(&self) -> Result<(), String> {
        let mut seen = HashSet::new();
        for (name, node) in self.entries() {
            if !seen.insert(name.to_ascii_lowercase()) {
                return Err(node.problem(&format!("{name:?} appears twice")));
            }
        }
        self.elements().into_iter().try_for_each(Self::check_names)
    }

    pub fn path(&self) -> &str {
        &self.path
    }

    pub fn is_used(&self) -> bool {
        self.is_used.get()
    }

    pub fn use_it(&self) {
        self.is_used.set(true);
    }

    /// Nothing inside needs another note.
    pub fn use_all(&self) {
        self.use_it();
        self.elements().into_iter().for_each(Self::use_all);
    }

    /// A setting inside this one. Traefik does not care about upper and lower case.
    pub fn get(&self, name: &str) -> Option<&Self> {
        let mut entries = self.entries().iter();
        let (_, node) = entries.find(|(known, _)| known.eq_ignore_ascii_case(name))?;
        node.use_it();
        Some(node)
    }

    /// Like `get`, for a setting that is further inside.
    pub fn find(&self, path: &[&str]) -> Option<&Self> {
        path.iter().try_fold(self, |node, name| node.get(name))
    }

    pub fn entries(&self) -> &[(String, Self)] {
        match &self.value {
            Value::Map(entries) => entries,
            _ => &[],
        }
    }

    /// The elements of a list. Labels write it as `name[0]`, `name[1]` and so on.
    pub fn elements(&self) -> Vec<&Self> {
        match &self.value {
            Value::Text(_) => Vec::new(),
            Value::List(items) => items.iter().collect(),
            Value::Map(entries) => entries.iter().map(|(_, node)| node).collect(),
        }
    }

    pub fn text(&self) -> Option<&str> {
        match &self.value {
            Value::Text(text) => Some(text),
            _ => None,
        }
    }

    /// A list of texts. Labels separate them by commas.
    pub fn texts(&self) -> Vec<&str> {
        match &self.value {
            Value::Text(text) => {
                let texts = text.split(',').map(str::trim);
                texts.filter(|text| !text.is_empty()).collect()
            }
            _ => {
                let elements = self.elements().into_iter().inspect(|node| node.use_it());
                elements.filter_map(Self::text).collect()
            }
        }
    }

    pub fn is_true(&self) -> bool {
        self.text()
            .is_some_and(|text| text.eq_ignore_ascii_case("true"))
    }

    /// Whether a group of settings is there, perhaps without any of them.
    pub fn is_on(&self) -> bool {
        !self
            .text()
            .is_some_and(|text| text.eq_ignore_ascii_case("false"))
    }

    /// Whether both mean the same, wherever they are.
    pub fn is_same(&self, other: &Self) -> bool {
        match (&self.value, &other.value) {
            (Value::Text(one), Value::Text(other)) => one == other,
            (Value::List(one), Value::List(other)) => {
                one.len() == other.len() && one.iter().zip(other).all(|(a, b)| a.is_same(b))
            }
            (Value::Map(one), Value::Map(others)) => {
                let is_in_others = |(name, node): &(String, Self)| {
                    let mut others = others.iter();
                    others.any(|(other, value)| name == other && node.is_same(value))
                };
                one.len() == others.len() && one.iter().all(is_in_others)
            }
            _ => false,
        }
    }

    pub fn problem(&self, message: &str) -> String {
        format!("{}:{}: {message}", self.file, self.line)
    }
}
