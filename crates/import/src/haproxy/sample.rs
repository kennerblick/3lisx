//! Expressions such as `req.hdr(host),lower`, alone or inside of texts.

/// A function with its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub name: String,
    pub arguments: Vec<String>,
}

/// What is asked for, and how it is changed afterwards.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    pub source: Call,
    pub converters: Vec<Call>,
}

impl Sample {
    pub fn read(text: &str) -> Option<Self> {
        let (sample, rest) = Self::start(text)?;
        rest.is_empty().then_some(sample)
    }

    /// Also returns what follows the expression.
    fn start(text: &str) -> Option<(Self, &str)> {
        let (source, mut rest) = call(text)?;
        let mut converters = Vec::new();
        while let Some(after) = rest.strip_prefix(',') {
            let (converter, after) = call(after)?;
            converters.push(converter);
            rest = after;
        }
        Some((Self { source, converters }, rest))
    }

    /// Whether it is the host that the visitor asked for, perhaps with a port.
    pub fn is_host(&self) -> bool {
        match (self.source.name.as_str(), &self.source.arguments[..]) {
            ("hdr" | "req.hdr" | "req.fhdr", [name]) => name.eq_ignore_ascii_case("host"),
            ("ssl_fc_sni" | "req.ssl_sni" | "req_ssl_sni", []) => true,
            _ => false,
        }
    }

    pub fn can_have_port(&self) -> bool {
        self.source.name.contains("hdr") && !self.converters.iter().any(Call::removes_port)
    }
}

impl Call {
    pub fn removes_port(&self) -> bool {
        match self.name.as_str() {
            "host_only" => true,
            "field" | "word" => self.arguments == ["1", ":"],
            _ => false,
        }
    }
}

fn call(text: &str) -> Option<(Call, &str)> {
    let is_name = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let (name, rest) = text.split_at(text.find(|c| !is_name(c)).unwrap_or(text.len()));
    if name.is_empty() {
        return None;
    }
    let (arguments, rest) = match rest.strip_prefix('(') {
        Some(rest) => arguments(rest)?,
        None => (Vec::new(), rest),
    };
    let name = name.into();
    Some((Call { name, arguments }, rest))
}

/// Everything until the closing parenthesis.
fn arguments(text: &str) -> Option<(Vec<String>, &str)> {
    let mut arguments = vec![String::new()];
    let mut quote = None;
    let mut rest = text.chars();
    while let Some(c) = rest.next() {
        let argument = arguments.last_mut()?;
        match (quote, c) {
            (Some(open), c) if open == c => quote = None,
            (Some(_), c) => argument.push(c),
            (None, '"' | '\'') => quote = Some(c),
            (None, ',') => arguments.push(String::new()),
            (None, ')') => {
                if arguments == [""] {
                    arguments.clear();
                }
                return Some((arguments, rest.as_str()));
            }
            (None, '\\') if rest.as_str().starts_with([',', '(', ')', ' ', '\\']) => {
                argument.extend(rest.next());
            }
            (None, c) => argument.push(c),
        }
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
pub enum Piece {
    Text(String),
    Sample(Sample),
}

/// Splits a text with `%[…]`. `None` if it contains something else that HAProxy inserts.
pub fn pieces(text: &str) -> Option<Vec<Piece>> {
    let mut pieces = Vec::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        pieces.push(Piece::Text(before.into()));
        if let Some(after) = after.strip_prefix('%') {
            pieces.push(Piece::Text("%".into()));
            rest = after;
            continue;
        }
        let (sample, after) = Sample::start(after.strip_prefix('[')?)?;
        pieces.push(Piece::Sample(sample));
        rest = after.strip_prefix(']')?;
    }
    pieces.push(Piece::Text(rest.into()));
    Some(pieces)
}

#[cfg(test)]
mod tests {
    use super::{Piece, Sample, pieces};

    fn describe(text: &str) -> Option<String> {
        let sample = Sample::read(text)?;
        let calls = [&[sample.source][..], &sample.converters].concat();
        let calls = calls.iter();
        let calls = calls.map(|call| format!("{}[{}]", call.name, call.arguments.join("|")));
        Some(calls.collect::<Vec<_>>().join(" "))
    }

    #[test]
    fn expressions_are_split() {
        for (text, expected) in [
            ("path", "path[]"),
            ("req.hdr(host),lower", "req.hdr[host] lower[]"),
            ("a(),b(1,:)", "a[] b[1|:]"),
            (r#"a(b),c("x,y)",'z',)"#, "a[b] c[x,y)|z|]"),
            (r"a(^www\.,\,)", r"a[^www\.|,]"),
        ] {
            assert_eq!(describe(text).as_deref(), Some(expected), "{text}");
        }
        for text in ["", "a(", "a b", "a,", "a(\"b)"] {
            assert_eq!(describe(text), None, "{text}");
        }
    }

    #[test]
    fn texts_contain_expressions() {
        let found = pieces("https://%[hdr(host),regsub([^.],x)]/100%%").unwrap();
        let samples = found.iter().filter(|p| matches!(p, Piece::Sample(_)));
        assert_eq!((found.len(), samples.count()), (5, 1));
        for text in ["%ci", "%[a", "%", "%{+Q}[a]"] {
            assert_eq!(pieces(text), None, "{text}");
        }
    }
}
