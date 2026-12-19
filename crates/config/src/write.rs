use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
    process, thread,
};

/// Replaces a file. A crash leaves either the old or the new content.
pub fn replace_file(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let new = new_file(path);
    write_file(&new, content, mode)?;
    rename_file(&new, path)
}

/// Creates a file with its whole content at once. One that exists already stays as it is,
/// also if another process creates it at this moment.
pub fn create_file(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    let unique = format!(".{}-{:?}", process::id(), thread::current().id());
    let mut name = OsString::from(path);
    name.push(unique);
    let new = PathBuf::from(name);
    write_file(&new, content, mode)?;
    let result = match fs::hard_link(&new, path) {
        Err(e) if e.kind() != ErrorKind::AlreadyExists => Err(e),
        _ => Ok(()),
    };
    fs::remove_file(&new)?;
    result
}

/// Where the next content of a file is prepared.
pub fn new_file(path: &Path) -> PathBuf {
    let mut name = OsString::from(path);
    name.push(".new");
    name.into()
}

/// Writes a file that does not exist yet, or is left over from a crash.
#[cfg_attr(not(unix), allow(unused_variables))]
pub fn write_file(path: &Path, content: &[u8], mode: u32) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, mode);
    let mut file = options.open(path)?;
    // The service is set up to remove rights from new files.
    #[cfg(unix)]
    file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(mode))?;
    file.write_all(content)?;
    file.sync_all()
}

pub fn rename_file(from: &Path, to: &Path) -> io::Result<()> {
    fs::rename(from, to)?;
    match to.parent() {
        // Only Unix can write the change of a directory to disk.
        Some(directory) if cfg!(unix) && directory != Path::new("") => {
            File::open(directory)?.sync_all()
        }
        _ => Ok(()),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::os::unix::fs::{PermissionsExt, symlink};

    use super::*;

    #[test]
    fn links_are_replaced_and_not_followed() {
        let directory = std::env::temp_dir().join(format!("elisx-write-{}", std::process::id()));
        fs::create_dir(&directory).unwrap();
        let (file, other) = (directory.join("file"), directory.join("other"));
        fs::write(&other, "untouched").unwrap();
        symlink(&other, &file).unwrap();
        symlink(&other, new_file(&file)).unwrap();

        replace_file(&file, b"new", 0o640).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "new");
        assert_eq!(fs::read_to_string(&other).unwrap(), "untouched");
        let mode = fs::symlink_metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o640);
        assert!(!new_file(&file).exists());
        fs::remove_dir_all(directory).unwrap();
    }
}
