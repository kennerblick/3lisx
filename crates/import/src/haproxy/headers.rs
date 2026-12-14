use super::proxy::Rule;
use crate::{
    Level::Differs,
    arrange::Settings,
    note::Notes,
    route::{backend_header, is_only_from_backends},
};

/// `set-header <name> <value>` and its relatives in `http-response`.
pub fn apply(notes: &mut Notes, rule: &Rule, is_always: bool, settings: &mut Settings) {
    let words: Vec<&str> = rule.words.iter().map(String::as_str).collect();
    let message = match words[..] {
        [_, name, ..] if is_only_from_backends(name) => {
            "3lisx would replace the headers of the backend, so this one is missing"
        }
        _ if !is_always => "headers are not possible under a condition, so this one is missing",
        ["del-header", name] => return settings.set_header(name, ""),
        ["set-header", _, value] if value.contains('%') => {
            "placeholders are not possible, so the header is missing"
        }
        ["set-header", name, value] => return settings.set_header(name, value.trim()),
        _ => "only a fixed value is possible, so this change is missing",
    };
    notes.add(Differs, rule.line, message);
}

/// What to say about a header for the backend, or why it is not possible.
pub fn for_backend(name: &str) -> Result<&'static str, &'static str> {
    match name.eq_ignore_ascii_case("host") {
        true => Err("the backend would get the host that the visitor asked for"),
        false => backend_header(name),
    }
}
