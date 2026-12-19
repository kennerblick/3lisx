use std::{
    fs::File,
    io::{Error, ErrorKind},
    path::Path,
};

use cap_std::{ambient_authority, fs::Dir};

use super::{failure, not_found};
use crate::answer::Refusal;

pub enum Found {
    File(File),
    Directory,
}

/// Whether a regular file exists below `root`. Needs no right to read it.
pub fn is_file(root: &Path, name: &str) -> bool {
    let directory = Dir::open_ambient_dir(root, ambient_authority());
    let metadata = directory.and_then(|directory| directory.metadata(name));
    metadata.is_ok_and(|metadata| metadata.is_file())
}

/// Opens a file below `root`. The operating system makes sure that no link leads
/// out of it. `root` is opened every time, because deployments may replace it.
pub fn open(root: &Path, name: &str) -> Result<Found, Refusal> {
    let directory = Dir::open_ambient_dir(root, ambient_authority())
        .map_err(|e| failure(format!("{}: {e}", root.display())))?;
    let refusal = |e: Error| refusal(name, &e);

    // Opening a named pipe would wait for ever, so look at it first.
    let metadata = directory.metadata(name).map_err(refusal)?;
    if metadata.is_dir() {
        return Ok(Found::Directory);
    }
    if !metadata.is_file() {
        return Err(not_found(format!("{name}: not a regular file")));
    }
    let file = directory.open(name).map_err(refusal)?;
    Ok(Found::File(file.into_std()))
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
