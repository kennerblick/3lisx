use std::{
    fs::File,
    io::{Error, ErrorKind},
    path::{Path, PathBuf},
};

use cap_std::{
    ambient_authority,
    fs::{Dir, OpenOptions},
};
use elisx_config::is_program;

use super::{failure, is_hidden, not_found};
use crate::answer::Refusal;

pub enum Found {
    File(File),
    Directory,
}

/// Whether a regular file exists below `root` that is not hidden. Needs no right to read it.
pub fn is_file(root: &Path, name: &str) -> bool {
    let found = Dir::open_ambient_dir(root, ambient_authority()).and_then(|directory| {
        let real = directory.canonicalize(name)?;
        Ok(!is_hidden_by_link(&real) && directory.metadata(&real)?.is_file())
    });
    found.unwrap_or(false)
}

/// Opens a file below `root`. The operating system makes sure that no link leads
/// out of it. `root` is opened every time, because deployments may replace it.
pub fn open(root: &Path, name: &str, programs: &[String]) -> Result<Found, Refusal> {
    let directory = Dir::open_ambient_dir(root, ambient_authority())
        .map_err(|e| failure(format!("{}: {e}", root.display())))?;
    let refusal = |e: Error| refusal(name, &e);
    let not_regular = || not_found(format!("{name}: not a regular file"));

    let file = match directory.open_with(name, &without_waiting()) {
        Ok(file) => file.into_std(),
        Err(error) => {
            return match directory.metadata(name) {
                // Nobody has to be able to list it.
                Ok(metadata) if metadata.is_dir() => Ok(Found::Directory),
                Ok(metadata) if !metadata.is_file() => Err(not_regular()),
                _ => Err(refusal(error)),
            };
        }
    };
    let metadata = file.metadata().map_err(refusal)?;
    if metadata.is_dir() {
        return Ok(Found::Directory);
    }
    if !metadata.is_file() {
        return Err(not_regular());
    }
    let real = real_name(&directory, &file, name).map_err(refusal)?;
    let file_name = real.file_name().unwrap_or_default().to_string_lossy();
    if is_hidden_by_link(&real) || is_program(&file_name, programs) {
        return Err(not_found(format!("{name}: leads to {}", real.display())));
    }
    Ok(Found::File(file))
}

/// Opening a named pipe would otherwise wait for ever.
fn without_waiting() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    cap_std::fs::OpenOptionsExt::custom_flags(
        &mut options,
        rustix::fs::OFlags::NONBLOCK.bits().cast_signed(),
    );
    options
}

/// The name below `root` without links. It belongs to the open file, so nobody can exchange a
/// link before it is checked.
#[cfg(target_os = "linux")]
fn real_name(root: &Dir, file: &File, _: &str) -> Result<PathBuf, Error> {
    use std::{
        fs::read_link,
        os::fd::{AsRawFd, RawFd},
    };
    let name = |fd: RawFd| read_link(format!("/proc/self/fd/{fd}"));
    let (root, file) = (name(root.as_raw_fd())?, name(file.as_raw_fd())?);
    let real = file.strip_prefix(root);
    real.map(Path::to_owned)
        .map_err(|_| ErrorKind::NotFound.into())
}

#[cfg(not(target_os = "linux"))]
fn real_name(root: &Dir, _: &File, name: &str) -> Result<PathBuf, Error> {
    root.canonicalize(name)
}

fn is_hidden_by_link(real: &Path) -> bool {
    let name = real.to_string_lossy().replace('\\', "/");
    // Kubernetes delivers a ConfigMap as links into a directory such as `..2026_01_01`.
    match name.split_once('/') {
        Some((first, rest)) if first.starts_with("..") => is_hidden(rest),
        _ => is_hidden(&name),
    }
}

/// Clients do not learn whether a file is missing or forbidden, the log does.
fn refusal(name: &str, error: &Error) -> Refusal {
    let reason = format!("{name}: {error}");
    match error.kind() {
        ErrorKind::NotFound
        | ErrorKind::NotADirectory
        | ErrorKind::PermissionDenied
        | ErrorKind::InvalidFilename => not_found(reason),
        _ => failure(reason),
    }
}
