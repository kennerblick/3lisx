//! Every configuration of HAProxy is refused or becomes readable TOML without other sites than
//! those that are announced.
#![no_main]

use elisx_config::parse;
use elisx_import::haproxy::import_text;
use libfuzzer_sys::fuzz_target;

const FILES: [&str; 3] = ["/certs/", "/certs/a.example.pem", "/certs/_.b.example.pem"];

fuzz_target!(|text: &str| {
    let Ok(import) = import_text(text, &FILES) else {
        return;
    };
    match parse(&import.text) {
        Ok(config) => assert_eq!(config.sites.len(), import.active_sites),
        Err(message) => panic!("{message}\n{}", import.text),
    }
});
