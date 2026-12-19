//! Splits lines into words, with quotes and environment variables as in HAProxy.

use std::str::Chars;

use crate::budget::{LONGEST_LINE, TOO_LONG};

pub type Variables<'a> = &'a dyn Fn(&str) -> Option<String>;

pub fn split(line: &str, variables: Variables) -> Result<Vec<String>, String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    let mut rest = line.chars();
    let mut length = line.len();
    while let Some(c) = rest.next() {
        if length > LONGEST_LINE {
            return Err(TOO_LONG.into());
        }
        if quote.is_none() && c == '#' {
            break;
        }
        if quote.is_none() && c.is_ascii_whitespace() {
            words.extend(word.take());
            continue;
        }
        let word = word.get_or_insert_default();
        match (quote, c) {
            (Some(open), c) if open == c => quote = None,
            (None, '"' | '\'') => quote = Some(c),
            (Some('\''), c) => word.push(c),
            (_, '\\') => word.push(escaped(&mut rest)),
            (Some('"'), '$') => {
                let value = variable(&mut rest, variables)?;
                length += value.len();
                *word += &value;
            }
            (_, c) => word.push(c),
        }
    }
    if quote.is_some() {
        return Err("a text is not closed".into());
    }
    words.extend(word);
    Ok(words)
}

/// What a backslash and the next characters stand for. Regular expressions such as `\.` keep
/// theirs.
fn escaped(rest: &mut Chars) -> char {
    let mut next = rest.clone();
    let found = match next.next() {
        Some(c @ (' ' | '\\' | '#' | '"' | '\'' | '$')) => c,
        Some('n') => '\n',
        Some('r') => '\r',
        Some('t') => '\t',
        Some('x') => {
            let digits = next.as_str().get(..2);
            let number = digits.and_then(|digits| u8::from_str_radix(digits, 16).ok());
            let Some(number) = number else { return '\\' };
            next.nth(1);
            number.into()
        }
        _ => return '\\',
    };
    *rest = next;
    found
}

/// `$NAME`, `${NAME}` or `${NAME-default}` without the first character.
fn variable(rest: &mut Chars, variables: Variables) -> Result<String, String> {
    let text = rest.as_str();
    let (inner, after) = match text.strip_prefix('{') {
        Some(text) => text.split_once('}').ok_or("a variable is not closed")?,
        None => {
            let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_';
            text.split_at(text.find(|c| !is_name(c)).unwrap_or(text.len()))
        }
    };
    *rest = after.chars();
    let (name, default) = match inner.split_once('-') {
        Some((name, default)) => (name, Some(default)),
        None => (inner, None),
    };
    // HAProxy sets these itself, and they only matter for its log.
    if name.is_empty() || name.starts_with("HAPROXY_") {
        return Ok(format!("${inner}"));
    }
    let value = variables(name).or_else(|| default.map(str::to_owned));
    value.ok_or_else(|| format!("the environment variable {name} is not set"))
}

#[cfg(test)]
mod tests {
    use super::split;

    fn words(line: &str) -> Result<String, String> {
        let variables = |name: &str| (name == "A").then(|| "x y".to_owned());
        Ok(split(line, &variables)?.join("|"))
    }

    #[test]
    fn words_are_split_as_in_haproxy() {
        for (line, expected) in [
            ("  a  b\tc # d", "a|b|c"),
            ("a#b", "a"),
            (r"a\ b \#c \\ \x41 \.d \", r"a b|#c|\|A|\.d|\"),
            (r#"a "b c"d 'e "f' """#, r#"a|b cd|e "f|"#),
            (r#""$A" "${A}z" $A '$A' "\$A""#, "x y|x yz|$A|$A|$A"),
            (r#""${B-c d}" "$" "$HAPROXY_X""#, "c d|$|$HAPROXY_X"),
            ("", ""),
        ] {
            assert_eq!(words(line).as_deref(), Ok(expected), "{line}");
        }
        for line in ["\"a", "'a", "\"$B\"", "\"${A\""] {
            assert!(words(line).is_err(), "{line}");
        }
    }
}
