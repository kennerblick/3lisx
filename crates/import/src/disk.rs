use std::{
    fs,
    path::{Path, PathBuf},
};

use crate::{
    budget::Budget,
    files::{fits, matching},
};

/// More files than this in a website are not looked at.
const MOST_ENTRIES: usize = 1_000_000;
/// Of all their names together. Links that lead to the same directories again and again make
/// them many and long.
const LONGEST_NAMES: usize = 64 << 20;

/// Where files are looked for.
#[derive(Clone, Copy)]
pub enum Disk<'a> {
    Real(&'a Budget),
    /// Only these exist, without content. Directories end with a slash.
    Listed(&'a [&'a str]),
    /// Names and contents of the only files.
    Held(&'a [(&'a str, &'a str)], &'a Budget),
}

impl Disk<'_> {
    pub fn has(self, path: &str) -> bool {
        match self {
            // Whoever may not look at a file must not assume that it is missing.
            Self::Real(_) => Path::new(path).try_exists().unwrap_or(true),
            Self::Held(files, _) => files
                .iter()
                .any(|(file, _)| Path::new(file).starts_with(path)),
            Self::Listed(files) => files.iter().any(|file| file.trim_end_matches('/') == path),
        }
    }

    pub fn read(self, path: &Path) -> Result<String, String> {
        match self {
            Self::Real(budget) => budget.read(path),
            Self::Listed(_) => Err("other files are not read".into()),
            Self::Held(files, budget) => {
                let name = path.display().to_string();
                let found = files.iter().find(|(file, _)| *file == name);
                let (_, content) = found.ok_or_else(|| format!("cannot read {name}"))?;
                budget.spend(&name, content.len())?;
                Ok((*content).to_owned())
            }
        }
    }

    /// All files that fit a pattern such as `sites/*.conf`, sorted by name.
    pub fn matching(self, pattern: &Path) -> Result<Vec<PathBuf>, String> {
        match self {
            Self::Real(_) => matching(pattern),
            Self::Listed(_) => Ok(Vec::new()),
            Self::Held(files, _) => fits(pattern, files.iter().map(|(file, _)| *file)),
        }
    }

    /// The files that `Include` of Apache means. A directory stands for everything in it.
    pub fn included(self, pattern: &Path) -> Result<Vec<String>, String> {
        let mut result = Vec::new();
        for path in self.matching(pattern)? {
            let name = path.display().to_string();
            if matches!(self, Self::Real(_)) && path.is_dir() {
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
            Self::Held(files, _) => {
                let inner = files
                    .iter()
                    .filter_map(|(file, _)| file.strip_prefix(directory));
                let inner = inner.filter(|rest| rest.is_empty() || rest.starts_with('/'));
                result.extend(inner.map(|rest| rest.trim_start_matches('/').to_owned()));
                if result.is_empty() {
                    return Err(format!("cannot read {directory}"));
                }
            }
            // A single file has nothing below it, but can be the target of `Alias`.
            Self::Real(_) if Path::new(directory).is_file() => result.push(String::new()),
            Self::Real(_) => {
                let mut open = vec![String::new()];
                let mut length = 0;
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
                        length += name.len();
                        result.push(name);
                        if result.len() > MOST_ENTRIES {
                            return Err(format!("{directory} contains too many files"));
                        }
                        if length > LONGEST_NAMES {
                            let message = "the names below it are too long together, perhaps links lead to the same directories";
                            return Err(format!("{directory}: {message}"));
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

    use super::{Budget, Disk};

    #[test]
    fn links_are_followed_once() {
        let directory = std::env::temp_dir().join(format!("elisx-disk-{}", std::process::id()));
        fs::create_dir_all(directory.join("a/b")).unwrap();
        fs::write(directory.join("a/b/c"), "").unwrap();
        symlink(directory.join("a"), directory.join("link")).unwrap();
        symlink(&directory, directory.join("a/up")).unwrap();
        symlink("missing", directory.join("broken")).unwrap();
        let found = Disk::Real(&Budget::default()).below(&directory.display().to_string());
        fs::remove_dir_all(&directory).unwrap();
        let expected = "a/ a/b/ a/b/c a/up broken link/ link/b/ link/b/c link/up";
        assert_eq!(found.unwrap().join(" "), expected);
    }

    /// Each of seven directories has ten links with long names to the next one, so the last
    /// one is reached a million times.
    #[test]
    fn links_to_the_same_directories_end_soon() {
        let directory = std::env::temp_dir().join(format!("elisx-stairs-{}", std::process::id()));
        for level in 0..7 {
            fs::create_dir_all(directory.join(level.to_string())).unwrap();
        }
        for level in 0..6 {
            for i in 0..10 {
                let name = format!("{i}{}", "x".repeat(240));
                let next = directory.join((level + 1).to_string());
                symlink(next, directory.join(level.to_string()).join(name)).unwrap();
            }
        }
        let found =
            Disk::Real(&Budget::default()).below(&directory.join("0").display().to_string());
        fs::remove_dir_all(&directory).unwrap();
        let found = found.map(|found| found.len());
        assert!(
            format!("{found:?}").contains("too long together"),
            "{found:?}"
        );
    }
}
