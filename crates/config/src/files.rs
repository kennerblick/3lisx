use std::{
    fs::{self, File, Metadata},
    io::{self, ErrorKind, Read},
    path::Path,
};

use zeroize::Zeroizing;

use crate::{Config, Problem, problem::Report};

/// Certificates, keys and lists of roots are much smaller. Larger files would only fill the memory.
pub const LARGEST_FILE: u64 = 1 << 20;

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
        Ok(meta) if private && mode(&meta) & 0o020 != 0 => report.error(
            at,
            format!("private key {path:?} can be changed by its group, run chmod g-w on it"),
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
    match check_private(Path::new(path)) {
        Ok(_) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => report.warn(
            at,
            "no certificate yet, HTTPS is refused for its hosts until it has been obtained",
        ),
        Err(e) => report.error(at, format!("cannot use {path:?}: {e}")),
    }
}

/// Reads a file that only its owner may access, as all keys that 3lisx writes itself.
pub fn read_private(path: &Path) -> io::Result<Zeroizing<Vec<u8>>> {
    let expected = check_private(path)?;
    let file = File::open(path)?;
    let meta = file.metadata()?;
    if identity(&meta) != identity(&expected) {
        return Err(io::Error::other("it was replaced at this moment"));
    }
    read_small(file, &meta)
}

/// Reads a file of the configuration, such as a certificate, that must neither be a pipe nor large.
/// `forbidden` are the rights that it must not have.
#[cfg(unix)]
pub fn read_file(path: &Path, forbidden: u32) -> io::Result<Zeroizing<Vec<u8>>> {
    let (file, meta) = open_regular(path)?;
    let rights = mode(&meta) & 0o777;
    if rights & forbidden != 0 {
        let allowed = 0o777 & !forbidden;
        let message = format!("its rights {rights:o} allow too much, at most {allowed:o}");
        return Err(io::Error::new(ErrorKind::PermissionDenied, message));
    }
    read_small(file, &meta)
}

/// Opens a file to read it, unless it is a pipe or a device. Links are followed.
pub fn open_regular(path: &Path) -> io::Result<(File, Metadata)> {
    let mut options = fs::OpenOptions::new();
    options.read(true);
    // Opening a pipe would wait for a writer. What is checked is what was opened.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        rustix::fs::OFlags::NONBLOCK.bits().cast_signed(),
    );
    let file = options.open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(io::Error::other("it is not a regular file"));
    }
    Ok((file, meta))
}

fn read_small(file: File, meta: &Metadata) -> io::Result<Zeroizing<Vec<u8>>> {
    if meta.len() > LARGEST_FILE {
        return Err(io::Error::other("it is larger than 1 MiB"));
    }
    let size = usize::try_from(meta.len()).unwrap_or_default();
    // One more byte, so that the buffer never grows and leaves a copy behind.
    let mut content = Zeroizing::new(Vec::with_capacity(size + 1));
    file.take(LARGEST_FILE).read_to_end(&mut content)?;
    Ok(content)
}

/// Whoever can write to a directory, or put a link in its place, can exchange the files there.
/// `forbidden` are the rights that others must not have.
#[cfg(unix)]
pub fn check_directory(path: &Path, forbidden: u32) -> Result<(), String> {
    let meta = fs::symlink_metadata(path).map_err(|e| format!("cannot access {path:?}: {e}"))?;
    if !meta.is_dir() {
        return Err(format!("{path:?} is a link or no directory"));
    }
    if owner(&meta) != rustix::process::geteuid().as_raw() {
        return Err(format!(
            "{path:?} does not belong to the user that runs 3lisx"
        ));
    }
    if mode(&meta) & forbidden != 0 {
        return Err(format!(
            "{path:?} is accessible to other users, run chmod 700 on it"
        ));
    }
    Ok(())
}

/// Only for development.
#[cfg(not(unix))]
pub fn check_directory(_: &Path, _: u32) -> Result<(), String> {
    Ok(())
}

/// A file of somebody else in the same directory, or a link to one, is a sign of an attack.
pub fn check_private(path: &Path) -> io::Result<Metadata> {
    let meta = fs::symlink_metadata(path)?;
    let refuse = |reason| Err(io::Error::new(ErrorKind::PermissionDenied, reason));
    if !meta.is_file() {
        return refuse("it is a link or no regular file");
    }
    if mode(&meta) & 0o077 != 0 {
        return refuse("it is accessible to other users, run chmod 600 on it");
    }
    let directory = fs::metadata(path.parent().unwrap_or(Path::new("/")))?;
    if owner(&meta) != owner(&directory) {
        return refuse("it does not belong to the owner of its directory");
    }
    Ok(meta)
}

#[cfg(unix)]
use unix::{identity, mode, owner};

#[cfg(unix)]
mod unix {
    use std::{fs::Metadata, os::unix::fs::MetadataExt};

    pub fn mode(meta: &Metadata) -> u32 {
        meta.mode()
    }

    pub fn owner(meta: &Metadata) -> u32 {
        meta.uid()
    }

    pub fn identity(meta: &Metadata) -> (u64, u64) {
        (meta.dev(), meta.ino())
    }
}

/// Only for development.
#[cfg(not(unix))]
use other::{identity, mode, owner};

#[cfg(not(unix))]
mod other {
    use std::fs::Metadata;

    pub fn mode(_: &Metadata) -> u32 {
        0
    }

    pub fn owner(_: &Metadata) {}

    pub fn identity(_: &Metadata) {}
}

/// Group access is allowed: `root:elisx 0640` is a common, sound setup.
fn exposed(meta: &Metadata) -> bool {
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
        let counts = [count(0o640), count(0o644), count(0o660)];
        std::fs::remove_file(&path).unwrap();
        assert_eq!(counts, [0, 1, 1]);
    }

    #[cfg(unix)]
    #[test]
    fn files_of_the_configuration_are_small_regular_and_not_changed_by_others() {
        use std::{os::unix::fs::PermissionsExt, process::Command, time::Instant};
        let directory = std::env::temp_dir().join(format!("elisx-small-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let (file, pipe) = (directory.join("file"), directory.join("pipe"));
        let allow = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        fs::write(&file, "certificate").unwrap();
        assert!(
            Command::new("mkfifo")
                .arg(&pipe)
                .status()
                .unwrap()
                .success()
        );

        allow(0o640);
        assert_eq!(read_file(&file, 0o027).unwrap().as_slice(), b"certificate");
        allow(0o660);
        let error = read_file(&file, 0o027).unwrap_err().to_string();
        assert!(error.contains("660 allow too much, at most 750"), "{error}");
        assert!(read_file(&file, 0).is_ok());
        let start = Instant::now();
        assert!(read_file(&pipe, 0).is_err());
        assert!(start.elapsed().as_secs() < 5);
        fs::write(&file, vec![b'x'; 1 << 20]).unwrap();
        assert!(read_file(&file, 0).is_ok());
        fs::write(&file, vec![b'x'; (1 << 20) + 1]).unwrap();
        assert!(
            read_file(&file, 0)
                .unwrap_err()
                .to_string()
                .contains("1 MiB")
        );
        allow(0o600);
        assert!(
            read_private(&file)
                .unwrap_err()
                .to_string()
                .contains("1 MiB")
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_files_are_neither_links_nor_shared() {
        use std::os::unix::fs::{PermissionsExt, symlink};
        let directory = std::env::temp_dir().join(format!("elisx-private-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let (file, link) = (directory.join("file"), directory.join("link"));
        let allow = |mode| fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
        fs::write(&file, "secret").unwrap();
        symlink(&file, &link).unwrap();

        allow(0o600);
        assert_eq!(read_private(&file).unwrap().as_slice(), b"secret");
        assert!(read_private(&link).is_err());
        assert!(read_private(&directory).is_err());
        allow(0o640);
        assert!(read_private(&file).is_err());
        fs::remove_dir_all(directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn private_files_belong_to_the_owner_of_the_directory() {
        use std::os::unix::fs::PermissionsExt;
        let shared = std::env::temp_dir();
        let file = shared.join(format!("elisx-owner-{}", std::process::id()));
        fs::write(&file, "secret").unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        let is_own = owner(&fs::metadata(&file).unwrap()) == owner(&fs::metadata(&shared).unwrap());
        let result = read_private(&file);
        fs::remove_file(&file).unwrap();
        assert_eq!(result.is_ok(), is_own);
    }
}
