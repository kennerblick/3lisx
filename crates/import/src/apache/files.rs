//! Directories with files. Their content decides which protection really matters.

use std::{collections::HashSet, rc::Rc};

use super::{
    Context, Place,
    access::Access,
    disk::Disk,
    pattern::Pattern,
    section::{Kind, Reason, Section},
    server::Server,
};
use crate::{
    Level::{Differs, NotNeeded},
    directive::Directive,
    note::Notes,
};

/// Apache runs them in any usual configuration.
const PROGRAMS: &str = "cgi fcgi phar php php3 php4 php5 php7 php8 phtml";

pub const HIDDEN: &str = "3lisx never delivers hidden files, except those in /.well-known";

pub fn explain_index(notes: &mut Notes, line: &Directive) {
    if line.arguments != ["index.html"] {
        let message = "only index.html is delivered for a directory";
        notes.add(Differs, line, message);
    }
}

pub fn explain_fallback(notes: &mut Notes, line: &Directive) {
    if !line.argument(0).eq_ignore_ascii_case("disabled") {
        let message = "missing files lead to status 404, nothing else takes their place";
        notes.add(Differs, line, message);
    }
}

/// Everything below a directory, or why it cannot be looked up.
pub type Content = Rc<Result<Vec<String>, String>>;

impl Context<'_> {
    pub fn content(&mut self, directory: &str) -> Content {
        let disk = self.disk;
        let known = self.contents.entry(directory.into());
        known
            .or_insert_with(|| Rc::new(disk.below(directory)))
            .clone()
    }
}

/// Looks for everything in a directory that Apache treats specially. `line` is the setting
/// that names it. Returns doubts, or why the directory cannot be used at all.
pub fn examine<'a>(
    context: &mut Context<'a>,
    server: &Server<'a>,
    place: &Place,
    line: &'a Directive,
    directory: &str,
) -> Result<Vec<String>, Reason<'a>> {
    let directory = directory.trim_end_matches('/');
    let is_https = place.is_https();
    if let Some(reason) = obstacle(server, directory, is_https) {
        return Err(reason);
    }
    let content = context.content(directory);
    let content = content.as_ref().as_ref().map_err(|message| {
        let message = format!("the import cannot find out what is protected: {message}");
        (line, message)
    })?;
    let mut search = Search {
        notes: &mut context.notes,
        server,
        disk: context.disk,
        is_https,
        endings: endings(server, line),
        seen: HashSet::new(),
        doubts: Vec::new(),
    };
    for (end, _) in directory.match_indices('/') {
        search.overrides(&directory[..end]);
    }
    search.overrides(directory);
    for path in content.iter().filter(|path| is_visible(path)) {
        let whole = format!("{directory}/{path}");
        match whole.strip_suffix('/') {
            // It is a single file.
            Some(file) if path.is_empty() => search.file(file),
            Some(inner) => search.directory(inner),
            None => search.file(&whole),
        }
    }
    search.explain_unused(directory);
    Ok(search.doubts)
}

fn is_visible(path: &str) -> bool {
    let mut parts = path.split('/');
    !parts.any(|part| part.starts_with('.') && part != ".well-known")
}

/// Why 3lisx cannot deliver files of this directory as Apache does.
fn obstacle<'a>(server: &Server<'a>, directory: &str, is_https: bool) -> Option<Reason<'a>> {
    let mut access = None;
    for section in server.directories(directory) {
        if let Some(reason) = section.obstacle_besides_access(is_https) {
            return Some(reason);
        }
        // The last one counts.
        access = section.access.or(access);
    }
    let (access, line) = access?;
    (access != Access::Everybody).then(|| (line, access.message().into()))
}

/// Endings of files that Apache runs or changes, with the settings that say so.
fn endings<'a>(server: &Server<'a>, line: &'a Directive) -> Vec<(String, &'a Directive)> {
    let usual = PROGRAMS.split(' ');
    let mut result: Vec<_> = usual.map(|end| (end.into(), line)).collect();
    let sections = server.sections.iter();
    let inner = sections.flat_map(|section| section.line.children());
    for line in server.lines().chain(inner) {
        let value = line.argument(0).to_lowercase();
        let is_special = match line.name.as_str() {
            "addhandler" => value != "default-handler",
            "addtype" => value.starts_with("application/x-httpd"),
            "addoutputfilter" => !["deflate", "brotli_compress"].contains(&&*value),
            _ => false,
        };
        if is_special {
            let endings = line.arguments.iter().skip(1);
            let endings = endings.map(|end| end.trim_start_matches('.').to_lowercase());
            result.extend(endings.map(|end| (end, line)));
        }
    }
    result
}

struct Search<'s, 'a> {
    notes: &'s mut Notes,
    server: &'s Server<'a>,
    disk: Disk<'a>,
    is_https: bool,
    endings: Vec<(String, &'a Directive)>,
    /// The lines that have led to a doubt.
    seen: HashSet<(String, usize)>,
    doubts: Vec<String>,
}

impl Search<'_, '_> {
    /// One example for each line is enough.
    fn doubt(&mut self, line: &Directive, message: &str) {
        if self.seen.insert((line.file.to_string(), line.line)) {
            self.doubts.push(self.notes.doubt(line, message));
        }
    }

    fn directory(&mut self, directory: &str) {
        if let Some((line, message)) = obstacle(self.server, directory, self.is_https) {
            self.doubt(line, &format!("counts for {directory}: {message}"));
        }
        self.overrides(directory);
    }

    /// Looks for `.htaccess`, if Apache would read it.
    fn overrides(&mut self, directory: &str) {
        let sections = self.server.directories(directory);
        let allowed = sections.filter_map(|section| section.allows_overrides);
        if allowed.last() != Some(true) {
            return;
        }
        let names = self.server.last("accessfilename");
        let usual = [".htaccess".to_owned()];
        for name in names.map_or(&usual[..], |line| &line.arguments) {
            let path = format!("{directory}/{name}");
            if self.disk.has(&path) {
                let file = Directive::new(path.into(), 1, name.clone());
                let message = "Apache also follows this file, but the import does not read it";
                self.doubt(&file, message);
            }
        }
    }

    fn file(&mut self, path: &str) {
        let (directory, name) = path.rsplit_once('/').unwrap_or_default();
        let server = self.server;
        for section in server.files(directory) {
            if section.pattern.fits_name(name)
                && let Some((line, message)) = section.obstacle(self.is_https)
            {
                self.doubt(line, &format!("counts for {path}: {message}"));
            }
        }
        let name = name.to_lowercase();
        let mut endings = self.endings.iter();
        let special = endings.find(|(end, _)| name.split('.').skip(1).any(|part| part == end));
        if let Some(&(_, line)) = special {
            let message = format!(
                "Apache runs or changes files like {path}, but 3lisx would show their source code"
            );
            self.doubt(line, &message);
        }
    }

    /// For sections that protect nothing yet.
    fn explain_unused(&mut self, directory: &str) {
        let server = self.server;
        for section in &server.sections {
            let is_here = match &section.pattern {
                Pattern::Text(path) => path.starts_with(directory),
                _ => true,
            };
            if section.kind == Kind::Files || (section.kind == Kind::Directory && is_here) {
                self.explain(section, directory);
            }
            for files in &section.files {
                self.explain(files, directory);
            }
        }
    }

    fn explain(&mut self, section: &Section, directory: &str) {
        let Some((line, _)) = section.obstacle(self.is_https) else {
            return;
        };
        if section.kind == Kind::Files && section.pattern.is_for_hidden_files() {
            self.notes.add(NotNeeded, section.line, HIDDEN);
        } else if !self.seen.contains(&(line.file.to_string(), line.line)) {
            let message =
                format!("nothing in {directory} needs this now, but 3lisx would deliver new files");
            self.notes.add(Differs, section.line, message);
        }
    }
}
