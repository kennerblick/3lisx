use url::Url;

/// Values of `href` and `src`, resolved against the page, without fragments.
/// ponytail: searches the text instead of parsing HTML; enough to find pages, links built by
/// scripts are missed.
pub fn links(base: &Url, html: &str) -> Vec<Url> {
    let lower = html.to_ascii_lowercase();
    let mut found = Vec::new();
    for attribute in ["href=", "src="] {
        let starts = lower
            .match_indices(attribute)
            .map(|(at, _)| at + attribute.len());
        for start in starts {
            let is_attribute =
                lower[..start - attribute.len()].ends_with(|c: char| c.is_ascii_whitespace());
            if let Some(value) = value_at(&html[start..])
                && is_attribute
                && let Some(link) = resolve(base, &value.replace("&amp;", "&"))
            {
                found.push(link);
            }
        }
    }
    found
}

/// A quoted or unquoted value at the start of the text.
fn value_at(text: &str) -> Option<&str> {
    let quote = text.chars().next()?;
    if quote == '"' || quote == '\'' {
        let rest = &text[1..];
        return rest.find(quote).map(|end| &rest[..end]);
    }
    let end = text.find(|c: char| c.is_ascii_whitespace() || c == '>');
    Some(&text[..end.unwrap_or(text.len())])
}

pub fn resolve(base: &Url, value: &str) -> Option<Url> {
    let mut url = base.join(value.trim()).ok()?;
    url.set_fragment(None);
    matches!(url.scheme(), "http" | "https").then_some(url)
}

/// Another port of the same host can be an internal service, so it is another site.
pub fn same_site(a: &Url, b: &Url) -> bool {
    a.origin() == b.origin()
}

/// The usual move from HTTP to HTTPS.
pub fn is_encrypted(target: &Url, start: &Url) -> bool {
    let is_usual = |url: &Url, scheme| url.scheme() == scheme && url.port().is_none();
    target.host_str() == start.host_str() && is_usual(start, "http") && is_usual(target, "https")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn other_ports_are_other_sites() {
        let url = |text: &str| Url::parse(text).unwrap();
        let start = url("http://a.example/");
        assert!(same_site(&url("http://a.example:80/x"), &start));
        for other in [
            "http://a.example:8080/",
            "https://a.example/",
            "http://b.example/",
        ] {
            assert!(!same_site(&url(other), &start), "{other}");
        }
        assert!(is_encrypted(&url("https://a.example/x"), &start));
        for other in ["https://a.example:8443/", "https://b.example/"] {
            assert!(!is_encrypted(&url(other), &start), "{other}");
        }
        assert!(!is_encrypted(&start, &url("https://a.example/")));
    }

    #[test]
    fn links_are_found_and_resolved() {
        let base = Url::parse("https://example.com/shop/list.html").unwrap();
        let html = r#"<a href="item?id=1&amp;b=2">x</a> <A HREF='/top#part'>
            <img src=logo.png alt=""> <a href="mailto:a@example.com"> <a data-href="/no">
            <a href="https://other.example/">"#;
        let found: Vec<String> = links(&base, html).iter().map(Url::to_string).collect();
        assert_eq!(
            found,
            [
                "https://example.com/shop/item?id=1&b=2",
                "https://example.com/top",
                "https://other.example/",
                "https://example.com/shop/logo.png",
            ]
        );
    }
}
