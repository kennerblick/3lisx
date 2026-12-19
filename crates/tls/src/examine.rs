use std::time::SystemTime;

use elisx_config::{Config, Problem, Severity, check_files, parse, validate};

use crate::{LoadedCertificates, check_certificates, system_roots};

/// A configuration without errors, and the certificates that were checked with it.
pub struct Checked {
    pub config: Config,
    /// Empty without a look at the files.
    pub certificates: LoadedCertificates,
}

/// Finds all problems of a configuration, with `files` also in the files it names. It is
/// only returned if none is an error.
pub fn examine(text: &str, files: bool) -> (Option<Checked>, Vec<Problem>) {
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
    let mut certificates = LoadedCertificates::default();
    if files {
        problems.extend(check_files(&config));
        let (loaded, found) = check_certificates(&config, &system_roots(), SystemTime::now());
        certificates = loaded;
        problems.extend(found);
    }
    let valid = !problems.iter().any(|p| p.severity == Severity::Error);
    let checked = Checked {
        config,
        certificates,
    };
    (valid.then_some(checked), problems)
}
