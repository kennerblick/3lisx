use crate::budget::{MOST_WORDS, TOO_MANY};

/// A word of a Caddyfile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub text: String,
    pub line: usize,
    /// Whether it is the first one of its line.
    pub is_first: bool,
    /// Quoted braces are ordinary text.
    pub is_quoted: bool,
}

impl Token {
    pub fn is(&self, text: &str) -> bool {
        !self.is_quoted && self.text == text
    }
}

/// Splits a file as Caddy does.
pub fn split(text: &str) -> Result<Vec<Token>, String> {
    let mut lexer = Lexer {
        rest: text,
        line: 1,
        is_first: true,
    };
    let mut tokens = Vec::new();
    while let Some(token) = lexer.next().map_err(|e| format!("{}: {e}", lexer.line))? {
        tokens.push(token);
        if tokens.len() > MOST_WORDS {
            return Err(format!("{}: {TOO_MANY}", lexer.line));
        }
    }
    Ok(tokens)
}

struct Lexer<'a> {
    rest: &'a str,
    line: usize,
    is_first: bool,
}

impl<'a> Lexer<'a> {
    fn next(&mut self) -> Result<Option<Token>, &'static str> {
        self.skip();
        let Some(first) = self.rest.chars().next() else {
            return Ok(None);
        };
        let mut token = Token {
            text: String::new(),
            line: self.line,
            is_first: self.is_first,
            is_quoted: true,
        };
        self.is_first = false;
        token.text = match first {
            '"' => self.quoted()?,
            '`' => {
                let (text, rest) = self.rest[1..].split_once('`').ok_or(UNCLOSED)?;
                self.advance(rest);
                text.into()
            }
            _ => match self.heredoc()? {
                Some(text) => text,
                None => {
                    token.is_quoted = false;
                    let end = self.rest.find(char::is_whitespace);
                    let (text, rest) = self.rest.split_at(end.unwrap_or(self.rest.len()));
                    self.advance(rest);
                    text.into()
                }
            },
        };
        Ok(Some(token))
    }

    /// Goes on there and counts the lines in between.
    fn advance(&mut self, rest: &'a str) {
        let passed = &self.rest[..self.rest.len() - rest.len()];
        self.line += passed.matches('\n').count();
        self.rest = rest;
    }

    /// Spaces, line breaks and comments.
    fn skip(&mut self) {
        loop {
            let rest = self
                .rest
                .trim_start_matches(|c: char| c.is_whitespace() && c != '\n');
            self.advance(rest);
            if let Some(rest) = rest.strip_prefix('\n') {
                self.advance(rest);
                self.is_first = true;
            } else if rest.starts_with('#') {
                self.advance(&rest[rest.find('\n').unwrap_or(rest.len())..]);
            } else if let Some(rest) = rest
                .strip_prefix("\\\n")
                .or_else(|| rest.strip_prefix("\\\r\n"))
            {
                // The line goes on in the next one.
                self.advance(rest);
            } else {
                return;
            }
        }
    }

    fn quoted(&mut self) -> Result<String, &'static str> {
        let mut text = String::new();
        let mut characters = self.rest.char_indices().skip(1).peekable();
        while let Some((position, c)) = characters.next() {
            match c {
                '"' => {
                    self.advance(&self.rest[position + 1..]);
                    return Ok(text);
                }
                '\\' => match characters.next_if(|(_, next)| *next == '"') {
                    Some(_) => text.push('"'),
                    None => text.push('\\'),
                },
                _ => text.push(c),
            }
        }
        Err(UNCLOSED)
    }

    /// `<<END` with all lines until one that begins with `END`.
    fn heredoc(&mut self) -> Result<Option<String>, &'static str> {
        let Some((marker, content)) = self
            .rest
            .strip_prefix("<<")
            .and_then(|r| r.split_once('\n'))
        else {
            return Ok(None);
        };
        let marker = marker.trim_end_matches('\r');
        let is_allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if marker.is_empty() || !marker.chars().all(is_allowed) {
            return Ok(None);
        }
        let mut lines = Vec::new();
        let mut rest = content;
        loop {
            let start = rest.trim_start_matches([' ', '\t']);
            if let Some(after) = start.strip_prefix(marker) {
                let indentation = &rest[..rest.len() - start.len()];
                let lines = lines.iter().map(|line: &&str| {
                    let line = line.trim_end_matches('\r');
                    line.strip_prefix(indentation).unwrap_or(line)
                });
                let text = lines.collect::<Vec<_>>().join("\n");
                self.advance(after);
                return Ok(Some(text));
            }
            let (line, after) = rest.split_once('\n').ok_or(UNCLOSED)?;
            lines.push(line);
            rest = after;
        }
    }
}

const UNCLOSED: &str = "a text is not closed";

#[cfg(test)]
mod tests {
    use super::*;

    /// Words separated by `|`, lines by `;`.
    fn words(text: &str) -> String {
        let tokens = split(text).unwrap().into_iter();
        let words = tokens.map(|t| format!("{}{}", if t.is_first { ";" } else { "|" }, t.text));
        words.collect()
    }

    #[test]
    fn words_are_split_as_in_caddy() {
        for (text, expected) in [
            ("a b # c\nd#e", ";a|b;d#e"),
            (r#"a "b c" "d\"e\n""#, r#";a|b c|d"e\n"#),
            ("a `b \" c` {", ";a|b \" c|{"),
            ("a \\\n b\nc", ";a|b;c"),
            ("a <<X\n  b\n   c\n  X 200\nd", ";a|b\n c|200;d"),
            ("a <<b", ";a|<<b"),
            ("a\r\nb\r\n", ";a;b"),
            ("", ""),
        ] {
            assert_eq!(words(text), expected, "{text}");
        }
        assert_eq!(split("a\n\"b\nc\" d").unwrap()[2].line, 3);
    }

    #[test]
    fn open_texts_are_refused() {
        for text in ["\"a", "`a", "a <<X\nb", "\"a\\\""] {
            assert!(split(text).is_err(), "{text}");
        }
    }
}
