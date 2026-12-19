//! Splits a file into lines and sections, without looking at their meaning.

use std::{iter::Peekable, sync::Arc, vec::IntoIter};

use crate::budget::{LONGEST_LINE, TOO_LONG, TOO_MANY};

/// Files that include each other several times could become endless.
pub const MOST_LINES: usize = 200_000;

const DEEPEST_SECTION: usize = 32;

/// A line with its continuations. A section such as `<Directory /srv>` has a block.
#[derive(Debug, Clone)]
pub struct Line {
    /// In lower case, for sections with their brackets.
    pub name: String,
    /// Everything behind the name, because variables can still change its words.
    pub text: String,
    pub block: Option<Vec<Line>>,
    pub file: Arc<str>,
    pub number: usize,
}

pub fn parse(file: &str, text: &str) -> Result<Vec<Line>, String> {
    let lines = join_lines(text).map_err(|message| format!("{file}:{message}"))?;
    let file: Arc<str> = file.into();
    let lines = lines.into_iter().map(|(number, text)| {
        let end = text.find(char::is_whitespace).unwrap_or(text.len());
        let (name, rest) = text.split_at(end);
        Line {
            name: name.into(),
            text: rest.trim().into(),
            block: None,
            file: file.clone(),
            number,
        }
    });
    let mut lines = lines.collect::<Vec<_>>().into_iter().peekable();
    block(&mut lines, None, 0)
}

/// Lines without comments, with the number where each one begins.
fn join_lines(text: &str) -> Result<Vec<(usize, String)>, String> {
    let mut result = Vec::new();
    let mut lines = text.lines().enumerate();
    while let Some((number, first)) = lines.next() {
        let mut line = first.to_owned();
        while line.ends_with('\\') {
            line.pop();
            let Some((_, next)) = lines.next() else { break };
            line += next;
        }
        let line = line.trim();
        if !line.is_empty() && !line.starts_with('#') {
            if line.len() > LONGEST_LINE {
                return Err(format!("{}: {TOO_LONG}", number + 1));
            }
            if result.len() == MOST_LINES {
                return Err(format!("{}: {TOO_MANY}", number + 1));
            }
            result.push((number + 1, line.to_owned()));
        }
    }
    Ok(result)
}

/// The lines until the end of the section, or of the file.
fn block(
    lines: &mut Peekable<IntoIter<Line>>,
    section: Option<&Line>,
    depth: usize,
) -> Result<Vec<Line>, String> {
    let mut result = Vec::new();
    while let Some(mut line) = lines.next() {
        let at = |message: String| format!("{}:{}: {message}", line.file, line.number);
        if let Some(name) = line.name.strip_prefix("</") {
            let name = format!("<{}>", name.trim_end_matches('>').to_lowercase());
            return match section {
                Some(section) if section.name == name => Ok(result),
                _ => Err(at(format!("there is no section {name} that ends here"))),
            };
        }
        if let Some(name) = line.name.strip_prefix('<') {
            let whole = format!("{name} {}", line.text);
            let Some(whole) = whole.trim_end().strip_suffix('>') else {
                return Err(at("the bracket of this section is not closed".into()));
            };
            if depth == DEEPEST_SECTION {
                return Err(at("too many sections inside each other".into()));
            }
            let end = whole.find(char::is_whitespace).unwrap_or(whole.len());
            let (name, text) = whole.split_at(end);
            line.name = format!("<{}>", name.to_lowercase());
            line.text = text.trim().into();
            line.block = Some(block(lines, Some(&line), depth + 1)?);
        } else {
            line.name = line.name.to_lowercase();
        }
        result.push(line);
    }
    match section {
        None => Ok(result),
        Some(Line {
            file, number, name, ..
        }) => Err(format!("{file}:{number}: {name} is not closed")),
    }
}

/// Words are separated by spaces. Quotes keep them together.
pub fn words(text: &str) -> Vec<String> {
    let mut result = Vec::new();
    let mut characters = text.chars().peekable();
    loop {
        while characters.next_if(|c| c.is_whitespace()).is_some() {}
        let Some(&first) = characters.peek() else {
            return result;
        };
        let quote = characters.next_if(|c| ['"', '\''].contains(c));
        let mut word = String::new();
        while let Some(c) = characters.next() {
            let ends = match quote {
                Some(quote) => c == quote,
                None => c.is_whitespace(),
            };
            if ends {
                break;
            }
            let is_escaped = |next: &char| *next == '\\' || quote.is_some() && *next == first;
            match c {
                '\\' => word.push(characters.next_if(is_escaped).unwrap_or(c)),
                _ => word.push(c),
            }
        }
        result.push(word);
    }
}

#[cfg(test)]
mod tests {
    use super::{parse, words};

    #[test]
    fn words_can_have_quotes() {
        let text = r#"a "b c" 'd "e' "f \"g\" \.h" i\.j k"l"#;
        let expected = ["a", "b c", "d \"e", "f \"g\" \\.h", "i\\.j", "k\"l"];
        assert_eq!(words(text), expected);
    }

    #[test]
    fn lines_can_go_on() {
        let lines = parse(
            "a",
            "# x \\\n y\nServerAlias a \\\n  b\n<If \"a > b\">\nX\n</If>",
        );
        let lines = lines.unwrap();
        assert_eq!((&*lines[0].text, lines[0].number), ("a   b", 3));
        assert_eq!((&*lines[1].name, &*lines[1].text), ("<if>", "\"a > b\""));
        assert_eq!(lines[1].block.as_ref().unwrap()[0].name, "x");
    }
}
