//! Files that include each other are refused or become readable TOML without other sites than
//! those that are announced. Lines such as `=== sites/a.conf` begin the next file.
#![no_main]

use elisx_config::parse;
use elisx_import::{apache, caddy, haproxy, nginx};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let mut files = vec![("/etc/web/main".to_owned(), String::new())];
    for line in text.split_inclusive('\n') {
        if let Some(name) = line.strip_prefix("=== ") {
            files.push((format!("/etc/web/{}", name.trim()), String::new()));
        } else if let Some((_, content)) = files.last_mut() {
            *content += line;
        }
    }
    let files: Vec<(&str, &str)> = files.iter().map(|(n, t)| (&**n, &**t)).collect();
    for import in [
        apache::import_files,
        caddy::import_files,
        haproxy::import_files,
        nginx::import_files,
    ] {
        let Ok(import) = import(&files) else { continue };
        match parse(&import.text) {
            Ok(config) => assert_eq!(config.sites.len(), import.active_sites),
            Err(message) => panic!("{message}\n{}", import.text),
        }
    }
});
