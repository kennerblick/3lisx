use hyper::{
    HeaderMap,
    header::{CACHE_CONTROL, HeaderValue},
};

/// The directives of all `Cache-Control` headers in lower case, empty without any. `None` if
/// one is not readable, because it could forbid something.
pub struct Directives(String);

impl Directives {
    pub fn of(headers: &HeaderMap) -> Option<Self> {
        let values = headers.get_all(CACHE_CONTROL).iter();
        let values: Option<Vec<&str>> = values.map(|value| value.to_str().ok()).collect();
        Some(Self(values?.join(", ").to_ascii_lowercase()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Whether one of the names occurs, with or without a value.
    pub fn contain(&self, names: &[&str]) -> bool {
        self.0.split(',').any(|directive| {
            let name = directive.split('=').next().unwrap_or_default();
            names.contains(&name.trim())
        })
    }
}

/// Keeps caches between 3lisx and the client from giving an answer to others, whatever the
/// backend allows. Other directives stay.
pub fn make_private(headers: &mut HeaderMap) {
    headers.remove("cdn-cache-control");
    headers.remove("surrogate-control");
    let directives = Directives::of(headers);
    // A quoted value may contain commas. It is not worth a parser.
    let readable = directives.filter(|directives| !directives.0.contains('"'));
    let others = readable
        .iter()
        .flat_map(|directives| directives.0.split(','));
    let mut kept: Vec<&str> = others
        .map(str::trim)
        .filter(|directive| {
            let name = directive.split('=').next().unwrap_or_default().trim();
            !["", "public", "private", "s-maxage"].contains(&name)
        })
        .collect();
    kept.push("private");
    let value = HeaderValue::from_str(&kept.join(", "));
    let value = value.unwrap_or(HeaderValue::from_static("private"));
    headers.insert(CACHE_CONTROL, value);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn private_answers_stay_private() {
        for (values, expected) in [
            (&[][..], "private"),
            (&["Public, max-age=60"], "max-age=60, private"),
            (&["max-age=60", "s-maxage=60"], "max-age=60, private"),
            (&["no-store"], "no-store, private"),
            (&["private=\"a, b\", max-age=60"], "private"),
        ] {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append(CACHE_CONTROL, HeaderValue::from_static(value));
            }
            headers.insert("cdn-cache-control", HeaderValue::from_static("public"));
            make_private(&mut headers);
            assert_eq!(headers.len(), 1);
            assert_eq!(headers[CACHE_CONTROL], expected);
        }
    }

    #[test]
    fn directives_are_found_in_any_spelling() {
        for (values, expected) in [
            (&["No-Transform"][..], true),
            (&["max-age=1,NO-TRANSFORM"], true),
            (&["max-age=1", "public , no-transform = x"], true),
            (&["x-no-transform"], false),
            (&["max-age=1"], false),
            (&[], false),
        ] {
            let mut headers = HeaderMap::new();
            for value in values {
                headers.append(CACHE_CONTROL, HeaderValue::from_static(value));
            }
            let directives = Directives::of(&headers).unwrap();
            assert_eq!(
                directives.contain(&["no-transform"]),
                expected,
                "{values:?}"
            );
        }
        let mut headers = HeaderMap::new();
        headers.append(CACHE_CONTROL, HeaderValue::from_bytes(b"\xff").unwrap());
        assert!(Directives::of(&headers).is_none());
    }
}
