use crate::Config;

/// Parses TOML into the model. Unknown keys are errors. The message names line and column,
/// but never a value: it ends up in logs, and the value can be a secret in the wrong place.
pub fn parse(text: &str) -> Result<Config, String> {
    toml::from_str(text).map_err(|e| {
        let start = e.span().map_or(0, |span| span.start);
        let before = text.get(..start).unwrap_or_default();
        let line = before.matches('\n').count() + 1;
        let column = before.chars().rev().take_while(|c| *c != '\n').count() + 1;
        let message = without_value(e.message());
        format!("line {line}, column {column}: {message}")
    })
}

/// Serde quotes a text of the wrong type, as in `invalid type: string "x", expected u16`.
fn without_value(message: &str) -> String {
    let value = message
        .split_once("string \"")
        .and_then(|(before, rest)| Some((before, rest.rsplit_once('"')?.1)));
    match value {
        Some((before, after)) => format!("{before}string{after}"),
        None => message.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_name_the_place_but_no_value() {
        let error = |text: &str| parse(text).unwrap_err();
        let wrong_type = "version = 1\n[limits]\nrequests = \"hunter2 \\\" x\"\n";
        let message = error(wrong_type);
        let expected = "line 3, column 12: invalid type: string, expected";
        assert!(message.starts_with(expected), "{message}");

        let broken = error("version = 1\npassword = \"hunter2\n");
        assert!(broken.starts_with("line 2, column "), "{broken}");
        let unknown = error("version = 1\npassword = \"hunter2\"\n");
        assert!(unknown.contains("unknown field `password`"), "{unknown}");
        for message in [message, broken, unknown] {
            assert!(!message.contains("hunter2"), "{message}");
        }
    }
}
