//! Every file of Traefik or Compose is refused or becomes readable TOML without other sites
//! than those that are announced.
#![no_main]

use elisx_config::parse;
use elisx_import::traefik::import_texts;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    for name in ["traefik.yml", "traefik.toml"] {
        let Ok(import) = import_texts(&[(name, text)]) else {
            continue;
        };
        match parse(&import.text) {
            Ok(config) => assert_eq!(config.sites.len(), import.active_sites),
            Err(message) => panic!("{message}\n{}", import.text),
        }
    }
});
