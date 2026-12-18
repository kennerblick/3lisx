//! No accepted path contains a dot segment, however a backend reads it, and an unambiguous one
//! has the same segments for every backend.
#![no_main]

use elisx_proxy::fuzzing::RoutePath;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|raw: &str| {
    let Some(path) = RoutePath::parse(raw) else {
        return;
    };
    let read = |text: &str| {
        text.replace("%2e", ".")
            .replace("%2f", "/")
            .replace("%5c", "/")
            .replace("%3b", ";")
            .replace('\\', "/")
    };
    let lower_case = raw.to_ascii_lowercase();
    let readable = read(&lower_case);
    for segment in readable.split('/') {
        let name = segment.split(';').next();
        assert!(!matches!(name, Some("." | "..")), "{raw:?}");
    }
    if path.is_unambiguous() {
        let separators = |text: &str| text.matches(['/', ';']).count();
        let read_twice = read(&lower_case.replace("%25", "%"));
        for reading in [readable, read_twice] {
            assert_eq!(separators(&reading), raw.matches('/').count(), "{raw:?}");
        }
    }
});
