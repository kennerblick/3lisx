use std::collections::HashSet;

use hyper::{
    HeaderMap,
    header::{
        ALT_SVC, CACHE_CONTROL, CONTENT_ENCODING, CONTENT_TYPE, HeaderName, LOCATION, SET_COOKIE,
        WWW_AUTHENTICATE,
    },
};
use serde::Serialize;

use crate::{
    fetch::Page,
    links::{resolve, same_site},
    rules::{
        CACHEABLE, COMPRESSED, COOKIES, EVENTS, HTTP3, PHP, REWRITES, Rule, SERVER_ERRORS,
        SERVER_LOGIN, WEBSOCKET,
    },
};

/// Examples shown for each finding.
const EXAMPLES: usize = 3;

#[derive(Debug, Serialize)]
pub struct Finding {
    #[serde(flatten)]
    pub rule: &'static Rule,
    /// Pages or links where it was seen.
    pub count: usize,
    pub examples: Vec<String>,
    #[serde(skip)]
    places: HashSet<String>,
}

#[derive(Default)]
pub struct Findings(Vec<Finding>);

impl Findings {
    pub fn add(&mut self, rule: &'static Rule, example: &str) {
        let index = match self.0.iter().position(|finding| finding.rule.id == rule.id) {
            Some(index) => index,
            None => {
                self.0.push(Finding {
                    rule,
                    count: 0,
                    examples: Vec::new(),
                    places: HashSet::new(),
                });
                self.0.len() - 1
            }
        };
        let finding = &mut self.0[index];
        if !finding.places.insert(example.to_owned()) {
            return;
        }
        finding.count += 1;
        if finding.examples.len() < EXAMPLES {
            finding.examples.push(example.to_owned());
        }
    }

    /// Obstacles first, the surest first within each kind.
    pub fn into_sorted(mut self) -> Vec<Finding> {
        self.0
            .sort_by_key(|finding| (finding.rule.kind, finding.rule.certainty));
        self.0
    }
}

pub fn judge(page: &Page, findings: &mut Findings) {
    let headers = &page.headers;
    let status = page.status;
    let path = &page.url[url::Position::BeforePath..url::Position::AfterQuery];
    let has = |name: &HeaderName, part: &str| texts(headers, name).any(|v| v.contains(part));

    if has(&HeaderName::from_static("x-powered-by"), "php") {
        findings.add(&PHP, path);
    }
    let login = texts(headers, &WWW_AUTHENTICATE)
        .any(|value| value.starts_with("basic") || value.starts_with("digest"));
    if status.as_u16() == 401 && login {
        findings.add(&SERVER_LOGIN, path);
    }
    if status.is_server_error() {
        findings.add(&SERVER_ERRORS, &format!("{path} ({status})"));
    }
    if has(&ALT_SVC, "h3") {
        findings.add(&HTTP3, path);
    }
    if headers.contains_key(SET_COOKIE) {
        findings.add(&COOKIES, path);
    }
    if has(&CONTENT_TYPE, "text/event-stream") {
        findings.add(&EVENTS, path);
    }
    if is_cacheable(headers) {
        findings.add(&CACHEABLE, path);
    }
    if texts(headers, &CONTENT_ENCODING).any(|value| value != "identity") {
        findings.add(&COMPRESSED, path);
    }
    let text = page.text.as_deref().unwrap_or_default();
    if ["new websocket(", "wss://", "ws://"]
        .iter()
        .any(|sign| text.to_ascii_lowercase().contains(sign))
    {
        findings.add(&WEBSOCKET, path);
    }
    if status.is_redirection()
        && let Some(target) = headers.get(LOCATION).and_then(|value| value.to_str().ok())
        && let Some(target) = resolve(&page.url, target)
        && same_site(&target, &page.url)
        && !is_same_path(page.url.path(), target.path())
    {
        findings.add(&REWRITES, &format!("{path} → {}", target.path()));
    }
}

/// Lower case values, so that names of directives and schemes compare easily.
fn texts<'a>(headers: &'a HeaderMap, name: &HeaderName) -> impl Iterator<Item = String> + 'a {
    let values = headers.get_all(name).iter();
    values.filter_map(|value| Some(value.to_str().ok()?.to_ascii_lowercase()))
}

fn is_cacheable(headers: &HeaderMap) -> bool {
    let directives: Vec<String> = texts(headers, &CACHE_CONTROL)
        .flat_map(|value| {
            value
                .split(',')
                .map(|d| d.trim().to_owned())
                .collect::<Vec<_>>()
        })
        .collect();
    let lasts = directives.iter().any(|directive| {
        let seconds = directive
            .strip_prefix("max-age=")
            .or_else(|| directive.strip_prefix("s-maxage="));
        seconds
            .and_then(|s| s.parse::<u64>().ok())
            .is_some_and(|s| s > 0)
    });
    let personal = directives
        .iter()
        .any(|d| matches!(d.as_str(), "private" | "no-store" | "no-cache"));
    lasts && !personal
}

/// Only a slash added or removed, as most servers do for directories.
fn is_same_path(a: &str, b: &str) -> bool {
    a.trim_end_matches('/') == b.trim_end_matches('/')
}

#[cfg(test)]
mod tests {
    use hyper::{StatusCode, header::HeaderValue};
    use url::Url;

    use super::*;

    fn ids(status: u16, headers: &[(&str, &str)], text: &str) -> Vec<&'static str> {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            let name = HeaderName::from_bytes(name.as_bytes()).unwrap();
            map.append(name, HeaderValue::from_str(value).unwrap());
        }
        let page = Page {
            url: Url::parse("https://example.com/a").unwrap(),
            status: StatusCode::from_u16(status).unwrap(),
            headers: map,
            text: Some(text.into()),
        };
        let mut findings = Findings::default();
        judge(&page, &mut findings);
        findings.into_sorted().iter().map(|f| f.rule.id).collect()
    }

    #[test]
    fn headers_and_text_are_judged() {
        assert_eq!(ids(200, &[], "<p>plain</p>"), Vec::<&str>::new());
        assert_eq!(ids(200, &[("X-Powered-By", "PHP/8.4")], ""), ["php"]);
        assert_eq!(
            ids(401, &[("WWW-Authenticate", "Basic realm=x")], ""),
            ["server-login"]
        );
        assert_eq!(
            ids(401, &[("WWW-Authenticate", "Bearer")], ""),
            Vec::<&str>::new()
        );
        assert_eq!(ids(502, &[], ""), ["server-errors"]);
        assert_eq!(ids(200, &[("Alt-Svc", "h3=\":443\"")], ""), ["http3"]);
        assert_eq!(
            ids(200, &[("Cache-Control", "public, max-age=600")], ""),
            ["cacheable"]
        );
        assert_eq!(
            ids(200, &[("Cache-Control", "private, max-age=600")], ""),
            Vec::<&str>::new()
        );
        assert_eq!(ids(200, &[], "let s = new WebSocket(url)"), ["websocket"]);
        assert_eq!(ids(301, &[("Location", "/b/c")], ""), ["rewrites"]);
        assert_eq!(ids(301, &[("Location", "/a/")], ""), Vec::<&str>::new());
        assert_eq!(
            ids(301, &[("Location", "https://other.example/x")], ""),
            Vec::<&str>::new()
        );
        assert_eq!(
            ids(
                200,
                &[("Set-Cookie", "id=1"), ("Content-Encoding", "gzip")],
                ""
            ),
            ["cookies", "compressed"]
        );
    }
}
