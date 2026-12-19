use std::path::{Path, PathBuf};

use glob::{MatchOptions, Pattern, glob_with};

use crate::budget::MOST_FILES;

/// As in a shell, `*` does not mean hidden files.
const PATTERNS: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: true,
};

/// All files that fit a pattern such as `sites/*.conf`, sorted by name.
pub fn matching(pattern: &Path) -> Result<Vec<PathBuf>, String> {
    let pattern = pattern.to_string_lossy();
    let files = glob_with(&pattern, PATTERNS).map_err(|e| format!("{pattern}: {e}"))?;
    let files = files.map(|file| file.map_err(|e| format!("cannot read {e}")));
    // One more than can be read, so that a pattern for the whole disk ends as well.
    files.take(MOST_FILES + 1).collect()
}

/// Those of the files that fit a pattern.
pub fn fits<'a>(
    pattern: &Path,
    files: impl Iterator<Item = &'a str>,
) -> Result<Vec<PathBuf>, String> {
    let name = pattern.to_string_lossy();
    let pattern = Pattern::new(&name).map_err(|e| format!("{name}: {e}"))?;
    let files = files.filter(|file| pattern.matches_with(file, PATTERNS));
    let mut files: Vec<PathBuf> = files.map(PathBuf::from).collect();
    files.sort();
    Ok(files)
}
