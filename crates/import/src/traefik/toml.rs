use std::sync::Arc;

use toml::{
    Spanned,
    de::{DeTable, DeValue, Error},
};

use super::tree::{Node, Value};

pub fn parse(file: &Arc<str>, text: &str) -> Result<Node, String> {
    let line_at = |position: usize| 1 + text[..position].matches('\n').count();
    let at = |e: Error| {
        let line = line_at(e.span().map_or(0, |span| span.start));
        format!("{file}:{line}: {}", e.message())
    };
    let table = DeTable::parse(text).map_err(at)?;
    let node = |position, value| Node::new(file, line_at(position), value);
    Ok(node(0, map(table.into_inner(), &node)))
}

fn map(table: DeTable, node: &impl Fn(usize, Value) -> Node) -> Value {
    let entries = table.into_iter().map(|(name, value)| {
        let position = name.span().start;
        let value = convert(value, node);
        (name.into_inner().into_owned(), node(position, value))
    });
    Value::Map(entries.collect())
}

fn convert(value: Spanned<DeValue>, node: &impl Fn(usize, Value) -> Node) -> Value {
    match value.into_inner() {
        DeValue::Table(table) => map(table, node),
        DeValue::Array(items) => {
            let items = items.into_iter().map(|item| {
                let position = item.span().start;
                node(position, convert(item, node))
            });
            Value::List(items.collect())
        }
        DeValue::String(text) => Value::Text(text.into_owned()),
        DeValue::Integer(number) => Value::Text(number.to_string()),
        DeValue::Float(number) => Value::Text(number.to_string()),
        DeValue::Boolean(is_true) => Value::Text(is_true.to_string()),
        DeValue::Datetime(time) => Value::Text(time.to_string()),
    }
}
