//! No accepted path contains a dot segment, however a backend reads it.
#![no_main]

use elisx_proxy::fuzzing::RoutePath;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|raw: &str| {
    if RoutePath::parse(raw).is_none() {
        return;
    }
    let readable = raw
        .to_ascii_lowercase()
        .replace("%2e", ".")
        .replace("%2f", "/")
        .replace("%5c", "/")
        .replace("%3b", ";")
        .replace('\\', "/");
    for segment in readable.split('/') {
        let name = segment.split(';').next();
        assert!(!matches!(name, Some("." | "..")), "{raw:?}");
    }
});
