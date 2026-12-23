//! Changes of single parts that the management gets as JSON. Before the first line break: the
//! active configuration.
#![no_main]

use elisx_admin::fuzzing::edit_fuzzed;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let (changes, active) = text.split_once('\n').unwrap_or((text, ""));
    edit_fuzzed(active, changes);
});
