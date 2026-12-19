//! The check of a certificate says what is wrong with it, whatever it contains.
#![no_main]

use elisx_tls::fuzzing::check_certificate;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|certificate: &[u8]| check_certificate(certificate));
