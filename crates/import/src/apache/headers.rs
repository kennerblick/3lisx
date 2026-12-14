use super::known::UNKNOWN;
use crate::{
    Level::Differs,
    arrange::Settings,
    directive::Directive,
    note::Notes,
    route::{backend_header, is_only_from_backends},
};

/// `Header [always] set <name> <value>` and its relatives.
pub fn apply(notes: &mut Notes, line: &Directive, settings: &mut Settings) {
    let words: Vec<&str> = line.arguments.iter().map(String::as_str).collect();
    let words = match words.split_first() {
        Some((first, rest)) if ["always", "onsuccess"].contains(&&*first.to_lowercase()) => rest,
        _ => &words,
    };
    let Some((action, words)) = words.split_first() else {
        return notes.add(Differs, line, UNKNOWN);
    };
    let message = match (action.to_lowercase().as_str(), words) {
        ("set" | "unset", [name, ..]) if is_only_from_backends(name) => {
            "3lisx would replace the headers of the backend, so this one is missing"
        }
        ("unset", [name]) => return settings.set_header(name, ""),
        ("set", [_, value]) if value.contains('%') => {
            "placeholders are not possible, so the header is missing"
        }
        ("set", [name, value]) => {
            settings.set_header(name, value.trim());
            "counts for all responses and replaces the header of the backend"
        }
        _ => "only a fixed value without a condition is possible, so this change is missing",
    };
    notes.add(Differs, line, message);
}

/// What to say about `RequestHeader`, or why it is not possible.
pub fn for_backend(line: &Directive) -> Result<&'static str, &'static str> {
    let action = line.argument(0).to_lowercase();
    let name = line.argument(1).trim_end_matches(':');
    match action.as_str() {
        "edit" | "edit*" | "note" | "" => Err(UNKNOWN),
        // Programs could take it for a variable. 3lisx does not start any.
        "unset" if name.eq_ignore_ascii_case("proxy") => {
            Ok("the backend gets this header, which only matters for CGI")
        }
        _ => backend_header(name),
    }
}
