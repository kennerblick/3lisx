use std::sync::Arc;

use crate::note::Place;

/// A name with arguments and perhaps a block, as NGINX and Caddy write their settings.
#[derive(Debug, Clone)]
pub struct Directive {
    pub name: String,
    pub arguments: Vec<String>,
    pub block: Option<Vec<Directive>>,
    pub file: Arc<str>,
    pub line: usize,
}

impl Place for Directive {
    fn file(&self) -> &Arc<str> {
        &self.file
    }

    fn line(&self) -> usize {
        self.line
    }

    fn setting(&self) -> &str {
        &self.name
    }
}

impl Directive {
    /// Without arguments and a block.
    pub fn new(file: Arc<str>, line: usize, name: String) -> Self {
        Self {
            name,
            arguments: Vec::new(),
            block: None,
            file,
            line,
        }
    }

    /// How many names and arguments it has, with those in its block.
    pub fn words(&self) -> usize {
        let inner = self.children().iter().map(Self::words);
        1 + self.arguments.len() + inner.sum::<usize>()
    }

    #[cfg(feature = "caddy")]
    pub fn last_word(&self) -> &str {
        self.arguments.last().unwrap_or(&self.name)
    }

    /// The argument with this number, or an empty text.
    pub fn argument(&self, number: usize) -> &str {
        self.arguments.get(number).map_or("", String::as_str)
    }

    /// What follows `name=` in one of the arguments.
    pub fn option(&self, name: &str) -> Option<&str> {
        let mut arguments = self.arguments.iter();
        arguments.find_map(|argument| argument.strip_prefix(name)?.strip_prefix('='))
    }

    pub fn has(&self, argument: &str) -> bool {
        self.arguments.iter().any(|known| known == argument)
    }

    pub fn children(&self) -> &[Self] {
        self.block.as_deref().unwrap_or_default()
    }

    pub fn named<'a>(&'a self, name: &str) -> impl Iterator<Item = &'a Self> + Clone {
        self.children().iter().filter(move |d| d.name == name)
    }
}
