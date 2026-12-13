use std::{fs, process::ExitCode, time::SystemTime};

use elisx_config::{Config, Problem, Severity, check_files, parse, validate};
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
    let (config, problems) = examine(&text, files);
    for problem in &problems {
        eprintln!("{problem}");
    }
    let Some(config) = config else {
        eprintln!("{path}: invalid");
        return Err(ExitCode::FAILURE);
    };
    Ok((config, text))
}

/// Finds all problems. The configuration is only returned if none is an error.
pub fn examine(text: &str, files: bool) -> (Option<Config>, Vec<Problem>) {
    let config = match parse(text) {
        Ok(config) => config,
        Err(message) => {
            let problem = Problem {
                severity: Severity::Error,
                at: "file".into(),
                message,
            };
            return (None, vec![problem]);
        }
    };
    let mut problems = validate(&config);
    if files {
        problems.extend(check_files(&config));
        problems.extend(check_certificates(
            &config,
            &system_roots(),
            SystemTime::now(),
        ));
    }
    let valid = !problems.iter().any(|p| p.severity == Severity::Error);
    (valid.then_some(config), problems)
}
