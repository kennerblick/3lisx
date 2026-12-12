use std::path::Path;

use crate::{Config, Problem, problem::Report};

/// Checks that referenced files exist and that private keys are not exposed to
/// other users. Contents are not inspected.
pub fn check_files(config: &Config) -> Vec<Problem> {
    let mut report = Report::default();
    for (i, certificate) in config.certificates.iter().enumerate() {
        let at = format!("certificate[{i}]");
        check_file(
            &mut report,
            format!("{at}.chain"),
            &certificate.chain,
            false,
        );
        check_file(&mut report, format!("{at}.key"), &certificate.key, true);
    }
    for (i, site) in config.sites.iter().enumerate() {
        for (j, route) in site.routes.iter().enumerate() {
            if let Some(root) = &route.root
                && !Path::new(root).is_dir()
            {
                report.error(
                    format!("site[{i}].route[{j}].root"),
                    format!("{root:?} is not an accessible directory"),
                );
            }
        }
    }
    report.0
}

fn check_file(report: &mut Report, at: String, path: &str, private: bool) {
    match std::fs::metadata(path) {
        Err(e) => report.error(at, format!("cannot access {path:?}: {e}")),
        Ok(meta) if !meta.is_file() => report.error(at, format!("{path:?} is not a regular file")),
        Ok(meta) if private && exposed(&meta) => report.error(
            at,
            format!("private key {path:?} is accessible to all users, run chmod o= on it"),
        ),
        Ok(_) => {}
    }
}

/// Group access is allowed: `root:elisx 0640` is a common, sound setup.
#[cfg(unix)]
fn exposed(meta: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode() & 0o007 != 0
}

#[cfg(not(unix))]
fn exposed(_: &std::fs::Metadata) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = include_str!("../../../examples/reverse-proxy.toml");

    #[test]
    fn missing_files_are_errors() {
        let found = check_files(&crate::parse(VALID).unwrap());
        assert_eq!(found.len(), 3, "{found:#?}");
    }

    #[cfg(unix)]
    #[test]
    fn world_readable_key_is_an_error() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!("elisx-key-{}", std::process::id()));
        std::fs::write(&path, "").unwrap();
        let count = |mode| {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            let mut report = Report::default();
            check_file(&mut report, "key".into(), path.to_str().unwrap(), true);
            report.0.len()
        };
        let counts = [count(0o640), count(0o644)];
        std::fs::remove_file(&path).unwrap();
        assert_eq!(counts, [0, 1]);
    }
}
