use std::sync::Arc;

use crate::note::Place;

const DEEPEST_BLOCK: usize = 32;

/// `name arguments;` or `name arguments { block }`.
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

/// Splits one file as NGINX does. Files that it includes are not read.
pub fn parse(file: &str, text: &str) -> Result<Vec<Directive>, String> {
    let mut parser = Parser {
        file: file.into(),
        rest: text,
        line: 1,
    };
    let directives = parser.block(0);
    directives.map_err(|message| format!("{file}:{}: {message}", parser.line))
}

struct Parser<'a> {
    file: Arc<str>,
    rest: &'a str,
    line: usize,
}

enum Token {
    Word(String),
    Semicolon,
    Open,
    Close,
    End,
}

impl Parser<'_> {
    fn block(&mut self, depth: usize) -> Result<Vec<Directive>, String> {
        if depth > DEEPEST_BLOCK {
            return Err("too many blocks inside each other".into());
        }
        let mut directives = Vec::new();
        loop {
            let name = match self.token()? {
                Token::Word(name) => name,
                Token::Close if depth > 0 => return Ok(directives),
                Token::End if depth == 0 => return Ok(directives),
                Token::End => return Err("a block is not closed with \"}\"".into()),
                _ => return Err("the name of a setting is missing".into()),
            };
            let line = self.line;
            let mut arguments = Vec::new();
            let block = loop {
                match self.token()? {
                    Token::Word(word) => arguments.push(word),
                    Token::Semicolon => break None,
                    Token::Open if name.ends_with("_by_lua_block") => {
                        self.skip_code()?;
                        break Some(Vec::new());
                    }
                    Token::Open => break Some(self.block(depth + 1)?),
                    _ => return Err(format!("{name:?} does not end with \";\"")),
                }
            };
            directives.push(Directive {
                name,
                arguments,
                block,
                file: self.file.clone(),
                line,
            });
        }
    }

    fn token(&mut self) -> Result<Token, String> {
        loop {
            match self.next() {
                None => return Ok(Token::End),
                Some('#') => while self.next().is_some_and(|c| c != '\n') {},
                Some(c) if c.is_ascii_whitespace() => {}
                Some(';') => return Ok(Token::Semicolon),
                Some('{') => return Ok(Token::Open),
                Some('}') => return Ok(Token::Close),
                Some(quote @ ('"' | '\'')) => return self.quoted(quote),
                Some(first) => return self.word(first),
            }
        }
    }

    fn quoted(&mut self, quote: char) -> Result<Token, String> {
        let mut word = String::new();
        loop {
            match self.next() {
                None => return Err("a quoted text has no end".into()),
                Some(c) if c == quote => break,
                Some(c) => self.push(&mut word, c)?,
            }
        }
        match self.rest.chars().next() {
            // As in `if ($host = "example.com")`.
            Some(')') => {
                self.next();
                word.push(')');
            }
            Some(c) if c.is_ascii_whitespace() || ";{".contains(c) => {}
            None => {}
            Some(c) => return Err(format!("unexpected {c:?} after a quoted text")),
        }
        Ok(Token::Word(word))
    }

    fn word(&mut self, first: char) -> Result<Token, String> {
        let mut word = String::new();
        self.push(&mut word, first)?;
        while let Some(c) = self.rest.chars().next() {
            let is_variable = c == '{' && word.ends_with('$');
            if c.is_ascii_whitespace() || c == ';' || (c == '{' && !is_variable) {
                break;
            }
            self.next();
            self.push(&mut word, c)?;
        }
        Ok(Token::Word(word))
    }

    /// Adds a character, or the one that a backslash stands for.
    fn push(&mut self, word: &mut String, c: char) -> Result<(), String> {
        match c {
            '\\' => match self.next() {
                Some(c @ ('"' | '\'' | '\\')) => word.push(c),
                Some('t') => word.push('\t'),
                Some('r') => word.push('\r'),
                Some('n') => word.push('\n'),
                Some(c) => word.extend(['\\', c]),
                None => word.push('\\'),
            },
            char::REPLACEMENT_CHARACTER => return Err("a setting is not in UTF-8".into()),
            c => word.push(c),
        }
        Ok(())
    }

    /// Lua code follows other rules.
    // ponytail: counts braces, also those in strings and comments of the code
    fn skip_code(&mut self) -> Result<(), String> {
        let mut open = 1;
        while open > 0 {
            match self.next() {
                Some('{') => open += 1,
                Some('}') => open -= 1,
                Some(_) => {}
                None => return Err("a block is not closed with \"}\"".into()),
            }
        }
        Ok(())
    }

    fn next(&mut self) -> Option<char> {
        let mut characters = self.rest.chars();
        let next = characters.next();
        self.rest = characters.as_str();
        self.line += usize::from(next == Some('\n'));
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str) -> Vec<Vec<String>> {
        let directives = parse("test", text).unwrap().into_iter();
        directives
            .map(|d| [vec![d.name], d.arguments].concat())
            .collect()
    }

    #[test]
    fn words_are_split_as_in_nginx() {
        assert_eq!(
            words("a b  c;\n# x; y\nd;"),
            [vec!["a", "b", "c"], vec!["d"]]
        );
        assert_eq!(words(r#"a "b ; {" 'c"d';"#), [["a", "b ; {", "c\"d"]]);
        assert_eq!(
            words(r#"a "b\"c" \.php$ a\nb;"#),
            [["a", "b\"c", "\\.php$", "a\nb"]]
        );
        assert_eq!(words("a ${host}x b#c;"), [["a", "${host}x", "b#c"]]);
        assert_eq!(
            words(r#"if ($host = "a b") {}"#),
            [["if", "($host", "=", "a b)"]]
        );
    }

    #[test]
    fn blocks_and_lines_are_known() {
        let text = "http {\n  server {\n    listen 80;\n  }\n}\nuser www;";
        let directives = parse("test", text).unwrap();
        let listen = &directives[0].children()[0].children()[0];
        assert_eq!((listen.name.as_str(), listen.line), ("listen", 3));
        assert_eq!(directives[1].line, 6);

        let code = "content_by_lua_block { if x then y = {} end } a;";
        assert_eq!(words(code), [["content_by_lua_block"], ["a"]]);
    }

    #[test]
    fn mistakes_name_their_line() {
        let deep = "a {".repeat(40);
        for wrong in [
            "a", "a {", "}", "a;\n;", "a \"b", "a 'b'c;", "a }", "{", &deep,
        ] {
            let message = parse("test", wrong).unwrap_err();
            assert!(message.starts_with("test:"), "{message}");
        }
        assert!(
            parse("test", "a;\n\nb }")
                .unwrap_err()
                .starts_with("test:3: ")
        );
        assert!(parse("test", "# \u{fffd}\na;").is_ok());
        assert!(parse("test", "a \u{fffd};").is_err());
    }
}
