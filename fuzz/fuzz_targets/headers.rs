//! Each line is a header. Whatever a client sends, the backend learns the true
//! client and no header meant for a single connection.
#![no_main]

use elisx_proxy::fuzzing::prepare_for_backend;
use http::{HeaderMap, HeaderName, HeaderValue};
use libfuzzer_sys::fuzz_target;

const SET_BY_PROXY: [(&str, &str); 5] = [
    ("host", "example.com"),
    ("x-forwarded-for", "192.0.2.1"),
    ("x-forwarded-host", "example.com"),
    ("x-forwarded-proto", "https"),
    ("x-real-ip", "192.0.2.1"),
];

fuzz_target!(|data: &[u8]| {
    let mut headers = parse(data);
    let nominated: Vec<String> = headers
        .get_all("connection")
        .iter()
        .flat_map(|value| {
            String::from_utf8_lossy(value.as_bytes())
                .split(',')
                .map(|name| name.trim().to_ascii_lowercase())
                .collect::<Vec<_>>()
        })
        .collect();

    let host = HeaderValue::from_static("example.com");
    let client = std::net::IpAddr::from([192, 0, 2, 1]);
    prepare_for_backend(&mut headers, &host, client, "https");

    for (name, value) in SET_BY_PROXY {
        let values: Vec<_> = headers.get_all(name).iter().collect();
        assert_eq!(values, [value], "{name}");
        headers.remove(name);
    }
    for name in headers.keys().map(HeaderName::as_str) {
        assert!(!nominated.iter().any(|n| n == name), "{name}");
        let plain = name.replace(|c: char| !c.is_ascii_alphanumeric(), "-");
        assert_ne!(plain, "x-real-ip");
        assert_ne!(plain, "remote-user");
        assert!(!plain.starts_with("x-forwarded-"), "{name}");
        assert!(
            ![
                "connection",
                "transfer-encoding",
                "content-length",
                "upgrade",
                "te"
            ]
            .contains(&name),
            "{name}"
        );
    }
});

fn parse(data: &[u8]) -> HeaderMap {
    let mut headers = HeaderMap::new();
    for line in data.split(|b| *b == b'\n') {
        let Some(colon) = line.iter().position(|b| *b == b':') else {
            continue;
        };
        let name = HeaderName::from_bytes(&line[..colon]);
        let value = HeaderValue::from_bytes(&line[colon + 1..]);
        if let (Ok(name), Ok(value)) = (name, value) {
            headers.append(name, value);
        }
    }
    headers
}
