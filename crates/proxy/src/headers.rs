use std::{collections::BTreeMap, fmt::Display, net::IpAddr};

use hyper::{
    HeaderMap,
    header::{
        CONNECTION, CONTENT_LENGTH, COOKIE, EXPECT, FORWARDED, HOST, HeaderName, HeaderValue,
        PROXY_AUTHENTICATE, PROXY_AUTHORIZATION, TE, TRAILER, TRANSFER_ENCODING, UPGRADE,
    },
};

const HOP_BY_HOP: [HeaderName; 10] = [
    CONNECTION,
    PROXY_AUTHENTICATE,
    PROXY_AUTHORIZATION,
    TE,
    TRAILER,
    TRANSFER_ENCODING,
    UPGRADE,
    HeaderName::from_static("keep-alive"),
    HeaderName::from_static("proxy-connection"),
    HeaderName::from_static("http2-settings"),
];

const X_FORWARDED_FOR: HeaderName = HeaderName::from_static("x-forwarded-for");
const X_FORWARDED_HOST: HeaderName = HeaderName::from_static("x-forwarded-host");
const X_FORWARDED_PROTO: HeaderName = HeaderName::from_static("x-forwarded-proto");
const X_REAL_IP: HeaderName = HeaderName::from_static("x-real-ip");
pub const X_FORWARDED_METHOD: HeaderName = HeaderName::from_static("x-forwarded-method");
pub const X_FORWARDED_URI: HeaderName = HeaderName::from_static("x-forwarded-uri");
pub const X_ORIGINAL_METHOD: HeaderName = HeaderName::from_static("x-original-method");
pub const X_ORIGINAL_URI: HeaderName = HeaderName::from_static("x-original-uri");
pub const X_ORIGINAL_URL: HeaderName = HeaderName::from_static("x-original-url");

/// Headers in which a client could lie about itself or about what it asks for. Some
/// backends believe the latter more than the path, which would lead around a login.
const FORGEABLE: [HeaderName; 13] = [
    FORWARDED,
    X_FORWARDED_FOR,
    X_FORWARDED_HOST,
    X_FORWARDED_PROTO,
    HeaderName::from_static("x-forwarded-port"),
    HeaderName::from_static("x-forwarded-prefix"),
    X_REAL_IP,
    X_FORWARDED_METHOD,
    X_FORWARDED_URI,
    X_ORIGINAL_METHOD,
    X_ORIGINAL_URI,
    X_ORIGINAL_URL,
    HeaderName::from_static("x-rewrite-url"),
];

pub fn remove_hop_by_hop(headers: &mut HeaderMap) {
    let nominated: Vec<HeaderName> = headers
        .get_all(CONNECTION)
        .iter()
        .flat_map(|value| value.as_bytes().split(|b| *b == b','))
        .filter_map(|name| HeaderName::from_bytes(name.trim_ascii()).ok())
        .collect();
    for name in nominated.iter().chain(&HOP_BY_HOP) {
        headers.remove(name);
    }
}

/// Turns client headers into those for a backend. The length is left out because
/// it is derived from the actual body.
pub fn prepare_for_backend(
    headers: &mut HeaderMap,
    host: &HeaderValue,
    client: IpAddr,
    scheme: &'static str,
) {
    remove_hop_by_hop(headers);
    headers.remove(CONTENT_LENGTH);
    headers.remove(EXPECT);
    remove_forged(headers, &FORGEABLE);
    join_cookies(headers);

    headers.insert(HOST, host.clone());
    headers.insert(X_FORWARDED_HOST, host.clone());
    headers.insert(X_FORWARDED_PROTO, HeaderValue::from_static(scheme));
    if let Ok(client) = HeaderValue::try_from(client.to_canonical().to_string()) {
        headers.insert(X_FORWARDED_FOR, client.clone());
        headers.insert(X_REAL_IP, client);
    }
}

/// Many backends treat `_` and `-` alike, so both spellings are removed.
pub fn remove_forged(headers: &mut HeaderMap, names: &[HeaderName]) {
    let plain = |name: &HeaderName| name.as_str().replace('_', "-");
    let forged: Vec<HeaderName> = headers
        .keys()
        .filter(|name| {
            let name = plain(name);
            names.iter().any(|known| plain(known) == name)
        })
        .cloned()
        .collect();
    for name in forged {
        headers.remove(name);
    }
}

/// HTTP/2 may split cookies over several headers, HTTP/1.1 may not.
fn join_cookies(headers: &mut HeaderMap) {
    let cookies: Vec<&[u8]> = headers
        .get_all(COOKIE)
        .iter()
        .map(HeaderValue::as_bytes)
        .collect();
    if cookies.len() > 1
        && let Ok(joined) = HeaderValue::from_bytes(&cookies.join(b"; ".as_slice()))
    {
        headers.insert(COOKIE, joined);
    }
}

/// What a site changes in its responses. Without a value, the header is removed.
pub struct HeaderRules(Vec<(HeaderName, Option<HeaderValue>)>);

impl HeaderRules {
    pub fn new(headers: &BTreeMap<String, String>) -> Result<Self, String> {
        let rule = |(name, value): (&String, &String)| {
            let wrong = |e: &dyn Display| format!("header {name:?}: {e}");
            let value = (!value.is_empty())
                .then(|| HeaderValue::from_str(value))
                .transpose()
                .map_err(|e| wrong(&e))?;
            Ok((name.parse().map_err(|e| wrong(&e))?, value))
        };
        headers.iter().map(rule).collect::<Result<_, _>>().map(Self)
    }

    pub fn apply(&self, headers: &mut HeaderMap) {
        for (name, value) in &self.0 {
            match value {
                Some(value) => drop(headers.insert(name, value.clone())),
                None => drop(headers.remove(name)),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_replace_and_remove() {
        let rules = [("Server", ""), ("X-Frame-Options", "DENY"), ("X-New", "1")]
            .map(|(name, value)| (name.into(), value.into()));
        let mut headers = HeaderMap::new();
        for (name, value) in [
            ("server", "a"),
            ("server", "b"),
            ("x-frame-options", "ALLOW"),
            ("x-frame-options", "SAMEORIGIN"),
            ("accept-ranges", "bytes"),
        ] {
            headers.append(name, HeaderValue::from_static(value));
        }
        HeaderRules::new(&rules.into()).unwrap().apply(&mut headers);
        assert_eq!(headers.len(), 3, "{headers:?}");
        assert_eq!(headers["x-frame-options"], "DENY");
        assert_eq!(headers["x-new"], "1");
    }

    fn prepared(headers: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.append(*name, HeaderValue::from_static(value));
        }
        let host = HeaderValue::from_static("example.com");
        let client = "::ffff:192.0.2.1".parse().unwrap();
        prepare_for_backend(&mut map, &host, client, "https");
        map
    }

    #[test]
    fn hop_by_hop_headers_are_removed() {
        let headers = prepared(&[
            ("connection", "close, X-Secret"),
            ("x-secret", "1"),
            ("transfer-encoding", "chunked"),
            ("content-length", "5"),
            ("upgrade", "websocket"),
            ("accept", "*/*"),
        ]);
        assert_eq!(headers.len(), 6, "{headers:?}");
        assert!(headers.contains_key("accept"));
    }

    #[test]
    fn unreadable_connection_option_does_not_hide_others() {
        let mut headers = HeaderMap::new();
        let options = HeaderValue::from_bytes(b"\xff, x-secret").unwrap();
        headers.insert(CONNECTION, options);
        headers.insert("x-secret", HeaderValue::from_static("1"));
        remove_hop_by_hop(&mut headers);
        assert!(headers.is_empty(), "{headers:?}");
    }

    #[test]
    fn client_cannot_forge_its_identity() {
        let headers = prepared(&[
            ("x-forwarded-for", "10.0.0.1"),
            ("x_forwarded_for", "10.0.0.1"),
            ("x-real-ip", "10.0.0.1"),
            ("X_Real_IP", "10.0.0.1"),
            ("forwarded", "for=10.0.0.1"),
            ("x-original-url", "/admin"),
            ("X_Rewrite_URL", "/admin"),
            ("x-forwarded-uri", "/public"),
            ("connection", "x-forwarded-for, host"),
        ]);
        assert_eq!(headers.len(), 5, "{headers:?}");
        assert_eq!(headers["x-forwarded-for"], "192.0.2.1");
        assert_eq!(headers["x-real-ip"], "192.0.2.1");
        assert_eq!(headers["x-forwarded-proto"], "https");
        assert_eq!(headers["host"], "example.com");
    }

    #[test]
    fn cookies_are_joined() {
        let headers = prepared(&[("cookie", "a=1"), ("cookie", "b=2")]);
        assert_eq!(headers.get_all("cookie").iter().count(), 1);
        assert_eq!(headers["cookie"], "a=1; b=2");
    }
}
