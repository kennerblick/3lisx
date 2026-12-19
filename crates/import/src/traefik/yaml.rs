use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use saphyr_parser::{Event, Parser, ScanError, Span, StrInput};

use super::tree::{DEEPEST, Node, Value};

/// Aliases could multiply a small file without end.
const MOST_NODES: usize = 200_000;

pub fn parse(file: &Arc<str>, text: &str) -> Result<Node, String> {
    let mut reader = Reader {
        file,
        parser: Parser::new_from_str(text),
        anchors: HashMap::new(),
        nodes: 0,
        line: 1,
    };
    let document = reader.document();
    document.map_err(|message| format!("{file}:{}: {message}", reader.line))
}

struct Reader<'a> {
    file: &'a Arc<str>,
    parser: Parser<'a, StrInput<'a>>,
    anchors: HashMap<usize, Node>,
    nodes: usize,
    line: usize,
}

impl<'a> Reader<'a> {
    fn next(&mut self) -> Result<Event<'a>, String> {
        let event: Option<Result<(Event, Span), ScanError>> = self.parser.next_event();
        match event {
            Some(Ok((event, span))) => {
                self.line = span.start.line();
                Ok(event)
            }
            Some(Err(e)) => {
                self.line = e.marker().line();
                Err(e.info().to_owned())
            }
            None => Ok(Event::StreamEnd),
        }
    }

    fn document(&mut self) -> Result<Node, String> {
        let mut document = Node::new(self.file, 1, Value::Map(Vec::new()));
        let mut documents = 0;
        loop {
            match self.next()? {
                Event::StreamEnd => return Ok(document),
                Event::StreamStart | Event::DocumentEnd | Event::Nothing => {}
                Event::DocumentStart(_) => {
                    documents += 1;
                    if documents > 1 {
                        return Err("only one document per file is possible".into());
                    }
                }
                event => document = self.node(event, 0)?,
            }
        }
    }

    fn node(&mut self, event: Event, depth: usize) -> Result<Node, String> {
        if depth > DEEPEST {
            return Err("too many settings inside each other".into());
        }
        let line = self.line;
        let (value, anchor) = match event {
            Event::Alias(anchor) => {
                let node = self.anchors.get(&anchor);
                let mut node = node.ok_or("this alias has no meaning here")?.clone();
                self.count(size(&node))?;
                node = Node::new(self.file, line, node.value);
                return Ok(node);
            }
            Event::Scalar(text, _, anchor, _) => (Value::Text(text.into_owned()), anchor),
            Event::SequenceStart(anchor, _) => (Value::List(self.list(depth)?), anchor),
            Event::MappingStart(anchor, _) => (Value::Map(self.map(depth)?), anchor),
            _ => return Err("a value is missing".into()),
        };
        self.count(1)?;
        let node = Node::new(self.file, line, value);
        if anchor > 0 {
            self.count(size(&node))?;
            self.anchors.insert(anchor, node.clone());
        }
        Ok(node)
    }

    fn list(&mut self, depth: usize) -> Result<Vec<Node>, String> {
        let mut items = Vec::new();
        loop {
            match self.next()? {
                Event::SequenceEnd => return Ok(items),
                event => items.push(self.node(event, depth + 1)?),
            }
        }
    }

    fn map(&mut self, depth: usize) -> Result<Vec<(String, Node)>, String> {
        let mut entries: Vec<(String, Node)> = Vec::new();
        let mut known = HashSet::new();
        let mut merged = Vec::new();
        loop {
            let name = match self.next()? {
                Event::MappingEnd => break,
                event => self.node(event, depth + 1)?,
            };
            let name = name.text().ok_or("a name must be a text")?.to_owned();
            let event = self.next()?;
            let node = self.node(event, depth + 1)?;
            if name == "<<" {
                merged.push(node);
            } else if !known.insert(name.clone()) {
                return Err(format!("{name:?} appears twice"));
            } else {
                entries.push((name, node));
            }
        }
        for node in merged {
            let maps = match node.value {
                Value::List(maps) => maps,
                _ => vec![node],
            };
            for (name, node) in maps.iter().flat_map(Node::entries) {
                if known.insert(name.clone()) {
                    entries.push((name.clone(), node.clone()));
                }
            }
        }
        Ok(entries)
    }

    fn count(&mut self, nodes: usize) -> Result<(), String> {
        self.nodes += nodes;
        match self.nodes > MOST_NODES {
            true => Err("there are too many settings".into()),
            false => Ok(()),
        }
    }
}

/// Also counts long texts, which an alias would copy.
fn size(node: &Node) -> usize {
    1 + node.text().map_or(0, str::len) / 32 + node.elements().into_iter().map(size).sum::<usize>()
}
