//! Files with too many settings are refused before they fill the memory. A process of its own,
//! because the system only tells the highest use of a whole process.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used)]

use std::{env, fs, process};

use elisx_import::{apache, caddy, nginx};

/// In MiB.
fn highest_use() -> usize {
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find_map(|line| line.strip_prefix("VmHWM:"));
    let size = line.unwrap().trim().trim_end_matches(" kB");
    size.parse::<usize>().unwrap() / 1024
}

#[test]
fn many_settings_do_not_fill_the_memory() {
    let file = env::temp_dir().join(format!("elisx-import-memory-{}", process::id()));
    let mut results = Vec::new();
    for (setting, import) in [
        ("a;", nginx::import as fn(&_) -> _),
        ("a\n", caddy::import),
        ("a\n", apache::import),
    ] {
        fs::write(&file, setting.repeat(8 << 20)).unwrap();
        results.push((import(&file).is_err(), highest_use()));
    }
    fs::remove_file(&file).unwrap();
    for (is_refused, memory) in results {
        assert!(is_refused);
        assert!(memory < 400, "{memory} MiB");
    }
}
