use std::path::Path;

use super::parser::parse;
use crate::{budget::Meter, directive::Directive, disk::Disk};

const DEEPEST_INCLUDE: usize = 16;

/// Reads a file with everything that it includes. `directory` is the one of the main file.
pub fn read(disk: Disk, path: &Path, directory: &Path) -> Result<Vec<Directive>, String> {
    let mut reader = Reader {
        disk,
        directory,
        meter: Meter::default(),
    };
    reader.file(path, 0)
}

struct Reader<'a> {
    disk: Disk<'a>,
    directory: &'a Path,
    meter: Meter,
}

impl Reader<'_> {
    fn file(&mut self, path: &Path, depth: usize) -> Result<Vec<Directive>, String> {
        let name = path.display().to_string();
        if depth > DEEPEST_INCLUDE {
            return Err(format!("{name}: too many files that include each other"));
        }
        let directives = parse(&name, &self.disk.read(path)?)?;
        let words = directives.iter().map(Directive::words).sum();
        let counted = self.meter.add(words, 0);
        counted.map_err(|message| format!("{name}: {message}"))?;
        self.insert_files(directives, depth)
    }

    fn insert_files(
        &mut self,
        directives: Vec<Directive>,
        depth: usize,
    ) -> Result<Vec<Directive>, String> {
        let mut result = Vec::new();
        for mut directive in directives {
            if directive.name == "include" && directive.block.is_none() {
                let files = self.included(&directive, depth);
                let at = |e| format!("{e}\nincluded in {}:{}", directive.file, directive.line);
                result.extend(files.map_err(at)?);
                continue;
            }
            if let Some(block) = directive.block {
                directive.block = Some(self.insert_files(block, depth)?);
            }
            result.push(directive);
        }
        Ok(result)
    }

    fn included(&mut self, include: &Directive, depth: usize) -> Result<Vec<Directive>, String> {
        let name = include.argument(0);
        let path = self.directory.join(name);
        if !name.contains(['*', '?', '[']) {
            return self.file(&path, depth + 1);
        }
        let mut result = Vec::new();
        for file in self.disk.matching(&path)? {
            result.extend(self.file(&file, depth + 1)?);
        }
        Ok(result)
    }
}
