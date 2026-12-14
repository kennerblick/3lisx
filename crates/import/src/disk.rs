use std::{fs, path::Path};

use crate::files::matching;

/// More files than this in a website are not looked at.
const MOST_ENTRIES: usize = 1_000_000;

/// Where files are looked for.
#[derive(Clone, Copy)]
pub enum Disk<'a> {
    Real,
    /// Only these exist. Directories end with a slash.
    Listed(&'a [&'a str]),
}

impl Disk<'_> {
    pub fn has(self, path: &str) -> bool {
        match self {
            // Whoever may not look at a file must not assume that it is missing.
            Self::Real => Path::new(path).try_exists().unwrap_or(true),
            Self::Listed(files) => files.iter().any(|file| file.trim_end_matches('/') == path),
        }
    }

    pub fn read(self, path: &Path) -> Result<String, String> {
        match self {
            Self::Real => match fs::read(path) {
                Ok(content) => Ok(String::from_utf8_lossy(&content).into_owned()),
                Err(e) => Err(format!("cannot read {}: {e}", path.display())),
            },
            Self::Listed(_) => Err("other files are not read".into()),
        }
    }

    /// The files that `Include` means. A directory stands for everything in it.
    pub fn included(self, pattern: &Path) -> Result<Vec<String>, String> {
        let Self::Real = self else {
            return Ok(Vec::new());
        };
        let mut result = Vec::new();
        for path in matching(pattern)? {
            let name = path.display().to_string();
            if path.is_dir() {
                let inner = self.below(&name)?.into_iter();
                let files = inner.filter(|inner| !inner.ends_with('/'));
                result.extend(files.map(|file| format!("{name}/{file}")));
            } else {
                result.push(name);
            }
        }
        Ok(result)
    }

    /// Everything below a directory, relative to it and sorted. Directories end with a
    /// slash.
    pub fn below(self, directory: &str) -> Result<Vec<String>, String> {
        let directory = directory.trim_end_matches('/');
        let mut result = Vec::new();
        match self {
            Self::Listed(files) => {
                let inner = files
                    .iter()
                    .filter_map(|file| file.strip_prefix(directory)?.strip_prefix('/'));
                result.extend(inner.filter(|file| !file.is_empty()).map(str::to_owned));
                if files.contains(&directory) {
                    result.push(String::new());
                } else if !self.has(directory) && result.is_empty() {
                    return Err(format!("cannot read {directory}"));
                }
            }
            // A single file has nothing below it, but can be the target of `Alias`.
            Self::Real if Path::new(directory).is_file() => result.push(String::new()),
            Self::Real => {
                let mut open = vec![String::new()];
                while let Some(inner) = open.pop() {
                    let path = format!("{directory}/{inner}");
                    let failed = |e| format!("cannot read {path}: {e}");
                    for entry in fs::read_dir(&path).map_err(failed)? {
                        let entry = entry.map_err(failed)?;
                        let name = entry.file_name();
                        let mut name = format!("{inner}{}", name.to_string_lossy());
                        let kind = entry.file_type().map_err(failed)?;
                        if kind.is_dir() || (kind.is_symlink() && leads_on(&entry.path())) {
                            name.push('/');
                            open.push(name.clone());
                        }
                        result.push(name);
                        if result.len() > MOST_ENTRIES {
                            return Err(format!("{directory} contains too many files"));
                        }
                    }
                }
            }
        }
        result.sort();
        Ok(result)
    }
}

/// Whether a link leads to a directory, but not to one around itself.
fn leads_on(link: &Path) -> bool {
    let target = link.canonicalize();
    let place = link.parent().map(Path::canonicalize);
    match (target, place) {
        (Ok(target), Some(Ok(place))) => target.is_dir() && !place.starts_with(target),
        _ => false,
    }
}

#[cfg(all(test, unix))]
mod tests {
    use std::{fs, os::unix::fs::symlink};

    use super::Disk;

    #[test]
    fn links_are_followed_once() {
        let directory = std::env::temp_dir().join(format!("elisx-disk-{}", std::process::id()));
        fs::create_dir_all(directory.join("a/b")).unwrap();
        fs::write(directory.join("a/b/c"), "").unwrap();
        symlink(directory.join("a"), directory.join("link")).unwrap();
        symlink(&directory, directory.join("a/up")).unwrap();
        symlink("missing", directory.join("broken")).unwrap();
        let found = Disk::Real.below(&directory.display().to_string());
        fs::remove_dir_all(&directory).unwrap();
        let expected = "a/ a/b/ a/b/c a/up broken link/ link/b/ link/b/c link/up";
        assert_eq!(found.unwrap().join(" "), expected);
    }
}
