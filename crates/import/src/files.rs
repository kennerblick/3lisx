use std::path::{Path, PathBuf};

use glob::{MatchOptions, glob_with};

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
    files.collect()
}
