use std::time::SystemTime;

use elisx_config::{Config, Problem, Severity, check_files, parse, validate};

use crate::{check_certificates, system_roots};

/// Finds all problems of a configuration, with `files` also in the files it names. It is
/// only returned if none is an error.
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
