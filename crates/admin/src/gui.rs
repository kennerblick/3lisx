//! Delivers the GUI from `web/`. It uses the same API as everybody else.

use std::net::Ipv4Addr;

use axum::{
    Router,
    extract::Request,
    http::{HeaderMap, HeaderName, HeaderValue, header, uri::Authority},
    middleware::Next,
    response::Response,
    routing::get,
};

/// Only the own files may run or be loaded, and no other page may embed this one.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
    frame-ancestors 'none'";

/// For a year. Without subdomains, they may belong to others.
const ONLY_HTTPS: HeaderValue = HeaderValue::from_static("max-age=31536000");

const HEADERS: [(HeaderName, &str); 5] = [
    (header::CACHE_CONTROL, "no-store"),
    (header::CONTENT_SECURITY_POLICY, POLICY),
    (header::REFERRER_POLICY, "no-referrer"),
    (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    (
        HeaderName::from_static("cross-origin-resource-policy"),
        "same-origin",
    ),
];

macro_rules! file {
    ($name:literal, $kind:literal) => {
        get(async || {
            let content = include_str!(concat!(env!("OUT_DIR"), "/", $name));
            ([(header::CONTENT_TYPE, $kind)], content)
        })
    };
}

pub fn routes<S: Clone + Send + Sync + 'static>() -> Router<S> {
    Router::new()
        .route("/", file!("index.html", "text/html; charset=utf-8"))
        .route("/app.js", file!("app.js", "text/javascript; charset=utf-8"))
        .route("/app.css", file!("app.css", "text/css; charset=utf-8"))
        .route("/icon.svg", file!("icon.svg", "image/svg+xml"))
}

/// Also for the API, in case a browser opens one of its answers.
pub async fn protect(request: Request, next: Next) -> Response {
    let has_name = has_name(request.headers());
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    for (name, value) in HEADERS {
        headers.insert(name, HeaderValue::from_static(value));
    }
    if has_name {
        headers.insert(header::STRICT_TRANSPORT_SECURITY, ONLY_HTTPS);
    }
    response
}

/// Whether the management is reached under a name of its own. Browsers ignore HSTS for
/// addresses, and for `localhost` it would also affect other programs.
fn has_name(headers: &HeaderMap) -> bool {
    let host = headers
        .get(header::HOST)
        .and_then(|host| host.to_str().ok());
    let Some(host) = host.and_then(|host| host.parse::<Authority>().ok()) else {
        return false;
    };
    let host = host.host().trim_end_matches('.').to_ascii_lowercase();
    let is_address = host.starts_with('[') || host.parse::<Ipv4Addr>().is_ok();
    !is_address && host != "localhost" && !host.ends_with(".localhost")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_names_are_remembered_for_https() {
        for (host, expected) in [
            ("admin.example.com", true),
            ("admin.example.com:9443", true),
            ("127.0.0.1:9443", false),
            ("[::1]:9443", false),
            ("localhost:9443", false),
            ("LOCALHOST.", false),
            ("a.localhost", false),
            ("a b", false),
        ] {
            let headers = HeaderMap::from_iter([(header::HOST, host.parse().unwrap())]);
            assert_eq!(has_name(&headers), expected, "{host}");
        }
        assert!(!has_name(&HeaderMap::new()));
    }
}
