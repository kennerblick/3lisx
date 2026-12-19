use std::{
    io::{self, ErrorKind},
    path::Path,
};

use crate::{Config, Problem, problem::Report};

/// Checks that referenced files exist and that private keys are not exposed to
/// other users. Contents are not inspected.
pub fn check_files(config: &Config) -> Vec<Problem> {
    let mut report = Report::default();
    for (i, certificate) in config.certificates.iter().enumerate() {
        let at = format!("certificate[{i}]");
        let Some(files) = config.files_of(certificate) else {
            continue;
        };
        if certificate.acme {
            check_stored_file(&mut report, format!("{at}.acme"), &files.key);
        } else {
            check_file(&mut report, format!("{at}.chain"), &files.chain, false);
            check_file(&mut report, format!("{at}.key"), &files.key, true);
        }
    }
    for (i, log) in config.logs.iter().enumerate() {
        if let Some(file) = &log.file {
            check_log(&mut report, format!("log[{i}].file"), Path::new(file));
        }
    }
    for (i, site) in config.sites.iter().enumerate() {
        for (j, route) in site.routes.iter().enumerate() {
            for (name, root) in [("root", &route.root), ("script_root", &route.script_root)] {
                if let Some(root) = root
                    && !Path::new(root).is_dir()
                {
                    report.error(
                        format!("site[{i}].route[{j}].{name}"),
                        format!("{root:?} is not an accessible directory"),
                    );
                }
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

/// The server creates the file, but not its directory.
fn check_log(report: &mut Report, at: String, path: &Path) {
    match std::fs::metadata(path) {
        Ok(meta) if !meta.is_file() => report.error(at, format!("{path:?} is not a regular file")),
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if !path.parent().is_some_and(Path::is_dir) {
                report.error(at, format!("the directory of {path:?} does not exist"));
            }
        }
        Err(e) => report.error(at, format!("cannot access {path:?}: {e}")),
    }
}

/// A file that 3lisx wrote itself, or will write.
fn check_stored_file(report: &mut Report, at: String, path: &str) {
    match is_private(Path::new(path)) {
        Ok(true) => {}
        Ok(false) => report.error(
            at,
            format!("{path:?} is accessible to other users, run chmod 600 on it"),
        ),
        Err(e) if e.kind() == ErrorKind::NotFound => report.warn(
            at,
            "no certificate yet, HTTPS is refused for its hosts until it has been obtained",
        ),
        Err(e) => report.error(at, format!("cannot access {path:?}: {e}")),
    }
}

/// Whether only the owner has access, as for all files that 3lisx writes itself.
pub fn is_private(path: &Path) -> io::Result<bool> {
    let meta = std::fs::metadata(path)?;
    Ok(meta.is_file() && mode(&meta) & 0o077 == 0)
}

#[cfg(unix)]
fn mode(meta: &std::fs::Metadata) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    meta.permissions().mode()
}

#[cfg(not(unix))]
fn mode(_: &std::fs::Metadata) -> u32 {
    0
}

/// Group access is allowed: `root:elisx 0640` is a common, sound setup.
fn exposed(meta: &std::fs::Metadata) -> bool {
    mode(meta) & 0o007 != 0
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
