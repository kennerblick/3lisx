//! Delivers the GUI from `web/`. It uses the same API as everybody else.

use axum::{
    Router,
    http::{HeaderName, header},
    response::Response,
    routing::get,
};

/// Only the own files may run or be loaded, and no other page may embed this one.
const POLICY: &str = "default-src 'none'; script-src 'self'; style-src 'self'; \
    img-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
    frame-ancestors 'none'";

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
pub async fn protect(mut response: Response) -> Response {
    for (name, value) in HEADERS {
        let value = header::HeaderValue::from_static(value);
        response.headers_mut().insert(name, value);
    }
    response
}
