//! An answer of a FastCGI backend, such as PHP-FPM.
#![no_main]

use elisx_proxy::fuzzing::read_fastcgi_answer;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|answer: &[u8]| read_fastcgi_answer(answer));
