use std::{fs, path::Path};

use glob::{MatchOptions, glob_with};

use super::parser::{Directive, parse};

const DEEPEST_INCLUDE: usize = 16;

/// As in a shell, `*` does not mean hidden files.
const PATTERNS: MatchOptions = MatchOptions {
    case_sensitive: true,
    require_literal_separator: true,
    require_literal_leading_dot: true,
};

/// Reads a file with everything that it includes. `directory` is the one of the main file.
pub fn read(path: &Path, directory: &Path) -> Result<Vec<Directive>, String> {
    read_file(path, directory, 0)
}

fn read_file(path: &Path, directory: &Path, depth: usize) -> Result<Vec<Directive>, String> {
    let name = path.display().to_string();
    if depth > DEEPEST_INCLUDE {
        return Err(format!("{name}: too many files that include each other"));
    }
    let content = fs::read(path).map_err(|e| format!("cannot read {name}: {e}"))?;
    let directives = parse(&name, &String::from_utf8_lossy(&content))?;
    insert_files(directives, directory, depth)
}

fn insert_files(
    directives: Vec<Directive>,
    directory: &Path,
    depth: usize,
) -> Result<Vec<Directive>, String> {
    let mut result = Vec::new();
    for mut directive in directives {
        if directive.name == "include" && directive.block.is_none() {
            let files = included(&directive, directory, depth);
            let at = |e| format!("{e}\nincluded in {}:{}", directive.file, directive.line);
            result.extend(files.map_err(at)?);
            continue;
        }
        if let Some(block) = directive.block {
            directive.block = Some(insert_files(block, directory, depth)?);
        }
        result.push(directive);
    }
    Ok(result)
}

fn included(include: &Directive, directory: &Path, depth: usize) -> Result<Vec<Directive>, String> {
    let name = include.argument(0);
    let path = directory.join(name);
    if !name.contains(['*', '?', '[']) {
        return read_file(&path, directory, depth + 1);
    }
    let pattern = path.to_string_lossy();
    let files = glob_with(&pattern, PATTERNS).map_err(|e| format!("{pattern}: {e}"))?;
    let mut result = Vec::new();
    for file in files {
        let file = file.map_err(|e| format!("cannot read {e}"))?;
        result.extend(read_file(&file, directory, depth + 1)?);
    }
    Ok(result)
}
