use std::slice::from_ref;

use super::known::UNKNOWN;
use crate::{
    Level::Differs, arrange::Settings, directive::Directive, note::Notes,
    route::is_only_from_backends,
};

/// Translates `header`, either with one change or with a block of them.
pub fn apply(notes: &mut Notes, line: &Directive, arguments: &[String], settings: &mut Settings) {
    if line.named("match").next().is_some() {
        let message = "headers for some responses only are not possible, so these are missing";
        return notes.add(Differs, line, message);
    }
    if !arguments.is_empty() {
        change(notes, line, arguments, settings);
    }
    for inner in line.children().iter().filter(|inner| inner.name != "defer") {
        let words = [from_ref(&inner.name), &inner.arguments[..]].concat();
        change(notes, inner, &words, settings);
    }
}

/// Name and value, where the first character of the name can say what happens. This is also
/// how `header_down` works.
pub fn change(notes: &mut Notes, line: &Directive, words: &[String], settings: &mut Settings) {
    let Some((field, values)) = words.split_first() else {
        return notes.add(Differs, line, UNKNOWN);
    };
    let name = field.trim_start_matches(['+', '-', '?', '>']);
    let message = if is_only_from_backends(name) {
        "3lisx would replace the headers of the backend, so this one is missing"
    } else if name.contains('*') || name.is_empty() {
        "only whole names are possible, so this change is missing"
    } else if field.starts_with('-') {
        return settings.set_header(name, "");
    } else {
        match values {
            [value] if value.contains('{') => {
                "placeholders are not possible, so the header is missing"
            }
            [value] => {
                settings.set_header(name, value.trim());
                "counts for all responses and replaces the header of the backend"
            }
            _ => "only a fixed value is possible, so this change is missing",
        }
    };
    notes.add(Differs, line, message);
}
