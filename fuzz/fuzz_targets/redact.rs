//! The query of a request, as it goes into the log.
#![no_main]

use elisx_proxy::fuzzing::redact;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|query: &str| {
    let once = redact(query);
    assert_eq!(redact(&once), once, "a second time hides more");
});
