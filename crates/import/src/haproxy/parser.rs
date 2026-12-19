//! Sections with their lines. Each line is a setting with its words.

use std::{collections::HashMap, sync::Arc};

use super::words::{Variables, split};
use crate::{budget::Meter, directive::Directive};

const SECTIONS: &str = "acme backend cache crt-store defaults fcgi-app frontend global \
                        healthcheck http-errors listen log-forward log-profile mailers peers \
                        program resolvers ring traces userlist";

pub struct Parser<'a> {
    variables: Variables<'a>,
    /// Those from `setenv`.
    own_variables: HashMap<String, String>,
    pub sections: Vec<Directive>,
    meter: Meter,
}

impl<'a> Parser<'a> {
    pub fn new(variables: Variables<'a>) -> Self {
        Self {
            variables,
            own_variables: HashMap::new(),
            sections: Vec::new(),
            meter: Meter::default(),
        }
    }

    /// Adds the sections of a file. Several files count as if they were one.
    pub fn read(&mut self, name: &str, text: &str) -> Result<(), String> {
        let file: Arc<str> = name.into();
        for (number, line) in (1..).zip(text.lines()) {
            let added = self.add(&file, number, line);
            added.map_err(|message| format!("{name}:{number}: {message}"))?;
        }
        Ok(())
    }

    fn add(&mut self, file: &Arc<str>, number: usize, line: &str) -> Result<(), String> {
        let own = &self.own_variables;
        let variables = |name: &str| own.get(name).cloned().or_else(|| (self.variables)(name));
        let words = split(line, &variables)?;
        self.meter
            .add(words.len(), words.iter().map(String::len).sum())?;
        let mut words = words.into_iter();
        let Some(name) = words.next() else {
            return Ok(());
        };
        if name.starts_with('.') {
            return Err(format!(
                "the import cannot decide about {:?}, so remove it from a copy of the file",
                name
            ));
        }
        let mut line = Directive::new(file.clone(), number, name);
        line.arguments = words.collect();
        if SECTIONS.split_whitespace().any(|known| known == line.name) {
            line.block = Some(Vec::new());
            self.sections.push(line);
            return Ok(());
        }
        if let ("setenv" | "presetenv", [name, value, ..]) = (&*line.name, &line.arguments[..]) {
            self.own_variables.insert(name.clone(), value.clone());
        }
        let section = self.sections.last_mut().and_then(|s| s.block.as_mut());
        let section = section.ok_or("there must be a section before the first setting")?;
        section.push(line);
        Ok(())
    }
}
