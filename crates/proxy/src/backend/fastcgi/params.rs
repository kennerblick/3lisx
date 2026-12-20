use hyper::{
    HeaderMap, Request,
    header::{CONTENT_TYPE, HeaderValue},
};

use super::record::start_request;
use crate::{handler::Visit, scripts::Script};

/// The parameters with which a web server describes a request (RFC 3875), and those that PHP
/// expects in addition. Expects headers that are already prepared for a backend.
pub fn request_head<B>(
    visit: &Visit<'_>,
    request: &Request<B>,
    script: &Script,
    body_length: u64,
) -> Vec<u8> {
    let uri = request.uri();
    let is_https = visit.scheme == "https";
    let port = visit.authority.port_u16();
    let port = port.unwrap_or(if is_https { 443 } else { 80 }).to_string();
    let length = match body_length {
        0 => String::new(),
        length => length.to_string(),
    };
    let client = visit.origin.client.to_canonical().to_string();
    let kind = request.headers().get(CONTENT_TYPE);

    let mut params = Params::default();
    for (name, value) in [
        ("GATEWAY_INTERFACE", "CGI/1.1"),
        ("SERVER_SOFTWARE", "3lisx"),
        ("SERVER_NAME", visit.authority.host()),
        ("SERVER_PORT", &port),
        ("SERVER_PROTOCOL", "HTTP/1.1"),
        ("REQUEST_METHOD", request.method().as_str()),
        ("REQUEST_SCHEME", visit.scheme),
        (
            "REQUEST_URI",
            uri.path_and_query().map_or("/", |u| u.as_str()),
        ),
        ("QUERY_STRING", uri.query().unwrap_or_default()),
        ("DOCUMENT_ROOT", &script.root),
        ("DOCUMENT_URI", &script.path),
        ("SCRIPT_NAME", &script.path),
        ("SCRIPT_FILENAME", &script.file()),
        ("REMOTE_ADDR", &client),
        ("CONTENT_LENGTH", &length),
        // PHP can be built to refuse requests without it.
        ("REDIRECT_STATUS", "200"),
    ] {
        params.add(name.as_bytes(), value.as_bytes());
    }
    let kind = kind.map(HeaderValue::as_bytes).unwrap_or_default();
    params.add(b"CONTENT_TYPE", kind);
    if is_https {
        params.add(b"HTTPS", b"on");
    }
    params.add_headers(request.headers());
    start_request(&params.0)
}

/// Removes headers that scripts could take for others: `-` becomes `_` for them, PHP-FPM does
/// the same with `.` and other characters, and `Proxy`
/// becomes `HTTP_PROXY`, the setting of many programs for their own requests (httpoxy).
pub fn remove_ambiguous(headers: &mut HeaderMap) {
    let names = headers.keys().filter(|name| {
        let name = name.as_str();
        let is_usual = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
        name == "proxy" || !name.bytes().all(is_usual)
    });
    for name in names.cloned().collect::<Vec<_>>() {
        headers.remove(name);
    }
}

#[derive(Default)]
struct Params(Vec<u8>);

impl Params {
    fn add(&mut self, name: &[u8], value: &[u8]) {
        self.add_length(name);
        self.add_length(value);
        self.0.extend_from_slice(name);
        self.0.extend_from_slice(value);
    }

    /// One byte for short texts, otherwise four, with the highest bit set.
    fn add_length(&mut self, text: &[u8]) {
        match u8::try_from(text.len()) {
            Ok(length @ ..=127) => self.0.push(length),
            _ => {
                let length = u32::try_from(text.len()).unwrap_or(u32::MAX);
                self.0.extend((length | 1 << 31).to_be_bytes());
            }
        }
    }

    fn add_headers(&mut self, headers: &HeaderMap) {
        for name in headers.keys().filter(|name| *name != CONTENT_TYPE) {
            let values: Vec<&[u8]> = headers
                .get_all(name)
                .iter()
                .map(HeaderValue::as_bytes)
                .collect();
            let name = name.as_str().to_ascii_uppercase().replace('-', "_");
            self.add(format!("HTTP_{name}").as_bytes(), &values.join(&b", "[..]));
        }
    }
}
