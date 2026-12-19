use hyper::{HeaderMap, header::CACHE_CONTROL};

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

#[cfg(test)]
mod tests {
    use hyper::header::HeaderValue;

    use super::*;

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
