use std::{collections::BTreeMap, fmt::Display, net::IpAddr};

use elisx_config::plain_name;
use hyper::{
    HeaderMap,
    header::{
        CONNECTION, CONTENT_LENGTH, COOKIE, EXPECT, HOST, HeaderName, HeaderValue,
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

/// Headers that only a proxy or a login server sets: who the client is, and what it asks for.
/// Some backends believe the latter more than the path. Also removed without a login in the
/// configuration, because the backend may trust them all the same (ADR-0055).
const FORGEABLE: [&str; 14] = [
    "cf-access-authenticated-user-email",
    "cf-connecting-ip",
    "cf-connecting-ipv6",
    "fastly-client-ip",
    "forwarded",
    "front-end-https",
    "true-client-ip",
    "x-client-ip",
    "x-cluster-client-ip",
    "x-host",
    "x-http-host-override",
    "x-real-ip",
    "x-scheme",
    "x-url-scheme",
];
/// The same for all headers that begin like this.
const FORGEABLE_STARTS: [&str; 16] = [
    "remote-",
    "ssl-client-",
    "tailscale-user-",
    "x-auth-request-",
    "x-auth-user",
    "x-authenticated-",
    "x-authentik-",
    "x-client-cert",
    "x-forwarded",
    "x-goog-authenticated-user-",
    "x-ms-client-principal",
    "x-original-",
    "x-remote-",
    "x-rewrite-",
    "x-ssl-client-",
    "x-webauth-",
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
    remove_where(headers, |name| {
        FORGEABLE.contains(&name) || FORGEABLE_STARTS.iter().any(|start| name.starts_with(start))
    });
    join_cookies(headers);

    headers.insert(HOST, host.clone());
    headers.insert(X_FORWARDED_HOST, host.clone());
    headers.insert(X_FORWARDED_PROTO, HeaderValue::from_static(scheme));
    if let Ok(client) = HeaderValue::try_from(client.to_canonical().to_string()) {
        headers.insert(X_FORWARDED_FOR, client.clone());
        headers.insert(X_REAL_IP, client);
    }
}

pub fn remove_forged(headers: &mut HeaderMap, names: &[HeaderName]) {
    remove_where(headers, |name| {
        names.iter().any(|known| plain_name(known.as_str()) == name)
    });
}

fn remove_where(headers: &mut HeaderMap, is_forged: impl Fn(&str) -> bool) {
    let names = headers.keys();
    let forged = names.filter(|name| is_forged(&plain_name(name.as_str())));
    for name in forged.cloned().collect::<Vec<_>>() {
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
            ("x-forwarded-ssl", "on"),
            ("X.Forwarded.User", "root"),
            ("x-client-ip", "10.0.0.1"),
            ("true-client-ip", "10.0.0.1"),
            ("cf-connecting-ip", "10.0.0.1"),
            ("x-original-host", "internal"),
            ("remote-user", "root"),
            ("Remote.User", "root"),
            ("remote~user", "root"),
            ("x-auth-request-email", "root"),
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
