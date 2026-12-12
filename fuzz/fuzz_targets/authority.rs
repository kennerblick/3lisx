//! First line: request target. Further lines: `Host` headers.
#![no_main]

use elisx_proxy::fuzzing::requested_authority;
use http::{Request, header::HOST};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let mut lines = text.split('\n');
    let mut request = Request::builder().uri(lines.next().unwrap_or_default());
    let hosts: Vec<&str> = lines.collect();
    for host in &hosts {
        request = request.header(HOST, *host);
    }
    let Ok(request) = request.body(()) else {
        return;
    };
    let Some(authority) = requested_authority(&request) else {
        return;
    };
    assert!(hosts.len() <= 1);
    assert!(
        hosts
            .iter()
            .all(|host| host.eq_ignore_ascii_case(authority.as_str()))
    );
    let forbidden = |c: char| !c.is_ascii_alphanumeric() && !"-_.:[]".contains(c);
    assert!(!authority.as_str().contains(forbidden), "{authority}");
});
