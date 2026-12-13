use std::{fs, process::ExitCode, time::SystemTime};

use elisx_config::{Config, Severity, check_files, parse, validate};
use elisx_tls::{check_certificates, system_roots};

pub fn check(path: &str, files: bool) -> ExitCode {
    if let Err(code) = load(path, files) {
        return code;
    }
    println!("{path}: valid");
    // "valid" must never claim more than was looked at.
    println!("not checked: upstream reachability, free ports");
    if !files {
        println!("not checked: files and certificates (--no-files)");
    }
    ExitCode::SUCCESS
}

/// Reads and checks a configuration and prints all problems. Returns it with its
/// text, an error contains the exit status.
pub fn load(path: &str, files: bool) -> Result<(Config, String), ExitCode> {
    let text = fs::read_to_string(path).map_err(|e| {
        eprintln!("error: cannot read {path}: {e}");
        ExitCode::from(2)
    })?;
    let config = parse(&text).map_err(|e| {
        eprintln!("error: {path}: {e}");
        ExitCode::FAILURE
    })?;

    let mut problems = validate(&config);
    if files {
        problems.extend(check_files(&config));
        problems.extend(check_certificates(
            &config,
            &system_roots(),
            SystemTime::now(),
        ));
    }
    for problem in &problems {
        eprintln!("{problem}");
    }
    if problems.iter().any(|p| p.severity == Severity::Error) {
        eprintln!("{path}: invalid");
        return Err(ExitCode::FAILURE);
    }
    Ok((config, text))
}
