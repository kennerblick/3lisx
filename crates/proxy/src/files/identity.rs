use std::fs::Metadata;

/// Recognises a file with unchanged content. The path and the modification time alone are not
/// enough: a new release behind the same link can have files with the same size and time.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct Identity {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    /// Set by the system at each change, programs cannot choose it.
    changed: (i64, i64),
}

impl Identity {
    /// `None` if the file has just changed: another change could get the same time.
    #[cfg(unix)]
    pub fn of(metadata: &Metadata) -> Option<Self> {
        use std::{
            os::unix::fs::MetadataExt,
            time::{Duration, SystemTime, UNIX_EPOCH},
        };

        const COARSEST_CLOCK: Duration = Duration::from_secs(2);

        let changed = Duration::from_secs(metadata.ctime().try_into().ok()?);
        let age = SystemTime::now().duration_since(UNIX_EPOCH + changed);
        (age.ok()? > COARSEST_CLOCK).then(|| Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.size(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }

    #[cfg(not(unix))]
    pub fn of(_: &Metadata) -> Option<Self> {
        None
    }
}
