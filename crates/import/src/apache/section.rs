//! Settings that only count for some directories, files or addresses.

use super::{
    access::{self, Access},
    files::{explain_fallback, explain_index},
    headers,
    known::explain,
    pattern::Pattern,
    rewrite,
};
use crate::{
    Level::{Differs, NotNeeded},
    directive::Directive,
    note::Notes,
    route::COMPRESSION,
};

const NO_PROGRAMS: &str =
    "the import does not translate programs, so visitors could see their source code";

/// Pages that Apache makes itself.
const OWN_PAGES: [&str; 4] = [
    "balancer-manager",
    "ldap-status",
    "server-info",
    "server-status",
];

/// Why something is left out, and the setting that is the reason.
pub type Reason<'a> = (&'a Directive, String);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Directory,
    Files,
    Location,
    Proxy,
}

#[derive(Debug, Clone)]
pub struct Section<'a> {
    pub kind: Kind,
    pub line: &'a Directive,
    pub pattern: Pattern,
    pub access: Option<(Access, &'a Directive)>,
    /// Something else that 3lisx cannot do.
    pub problem: Option<Reason<'a>>,
    /// `SSLRequireSSL`, which is only a problem for HTTP.
    pub needs_https: Option<&'a Directive>,
    /// Whether it is for a page that Apache makes itself.
    pub has_own_page: bool,
    /// Whether Apache reads `.htaccess` there.
    pub allows_overrides: Option<bool>,
    /// Sections for files in this directory.
    pub files: Vec<Section<'a>>,
}

/// The kind of section that this is, if it is one of these.
pub fn kind(line: &Directive) -> Option<Kind> {
    Some(match line.name.as_str() {
        "<directory>" | "<directorymatch>" => Kind::Directory,
        "<files>" | "<filesmatch>" => Kind::Files,
        "<location>" | "<locationmatch>" => Kind::Location,
        "<proxy>" | "<proxymatch>" => Kind::Proxy,
        _ => return None,
    })
}

impl<'a> Section<'a> {
    pub fn read(notes: &mut Notes, line: &'a Directive, kind: Kind) -> Self {
        let mut section = Self {
            kind,
            line,
            pattern: Pattern::of_section(line),
            access: access::of(line.children()),
            problem: None,
            needs_https: None,
            has_own_page: false,
            allows_overrides: None,
            files: Vec::new(),
        };
        for inner in line.children() {
            if let Err(message) = section.apply(notes, inner) {
                section.problem.get_or_insert((inner, message.into()));
            }
        }
        section
    }

    fn apply(&mut self, notes: &mut Notes, line: &'a Directive) -> Result<(), &'static str> {
        let value = line.argument(0).to_lowercase();
        match line.name.as_str() {
            name if access::is_about_access(name) => {}
            "allowoverride" | "allowoverridelist" => {
                let allows = value != "none";
                // Both settings can allow something.
                *self.allows_overrides.get_or_insert(false) |= allows;
            }
            "<files>" | "<filesmatch>" if self.kind == Kind::Directory => {
                self.files.push(Section::read(notes, line, Kind::Files));
            }
            "sethandler" => {
                self.has_own_page = OWN_PAGES.contains(&&*value);
                let is_harmless = ["none", "default-handler"].contains(&&*value);
                if !self.has_own_page && !is_harmless {
                    return Err(NO_PROGRAMS);
                }
            }
            "sslrequiressl" => self.needs_https = Some(line),
            "sslverifyclient" if value != "none" => {
                return Err("3lisx cannot ask visitors for a certificate");
            }
            "sslverifyclient" => {}
            "options" => explain_options(notes, line),
            "proxypass" | "redirect" if self.kind == Kind::Location => {}
            "balancermember" | "proxyset" if self.kind == Kind::Proxy => {}
            "header" | "limitrequestbody" => {
                let message = "only possible for a whole site, so it is missing here";
                notes.add(Differs, line, message);
            }
            "requestheader" if self.kind != Kind::Location => {
                notes.add(NotNeeded, line, "there is no backend for files");
            }
            "requestheader" => {
                let message = headers::for_backend(line)?;
                notes.add(Differs, line, message);
            }
            "directoryindex" => explain_index(notes, line),
            "fallbackresource" => explain_fallback(notes, line),
            "rewriterule" => rewrite::explain_inner(notes, self.line, line)?,
            "rewriteoptions" => notes.add(NotNeeded, line, "every rule has its own note"),
            "addhandler" | "addtype" | "addoutputfilter" => {}
            "setoutputfilter" if ["deflate", "brotli_compress"].contains(&&*value) => {
                notes.add(Differs, line, COMPRESSION);
            }
            _ => explain(notes, line)?,
        }
        Ok(())
    }

    /// Why 3lisx cannot do the same, if it cannot.
    pub fn obstacle(&self, is_https: bool) -> Option<Reason<'a>> {
        if let Some((access, line)) = self.access
            && access != Access::Everybody
        {
            return Some((line, access.message().into()));
        }
        self.obstacle_besides_access(is_https)
    }

    pub fn obstacle_besides_access(&self, is_https: bool) -> Option<Reason<'a>> {
        match self.needs_https {
            Some(line) if !is_https => {
                let message = "3lisx would also show this without encryption";
                Some((line, message.into()))
            }
            _ => self.problem.clone(),
        }
    }
}

pub fn explain_options(notes: &mut Notes, line: &Directive) {
    let has = |wanted: &str| {
        let mut words = line.arguments.iter();
        words.any(|word| word.trim_start_matches('+').eq_ignore_ascii_case(wanted))
    };
    if has("indexes") || has("all") {
        notes.add(Differs, line, "there are no directory listings");
    }
    if has("multiviews") {
        notes.add(
            Differs,
            line,
            "only files with the requested name can be delivered",
        );
    }
    notes.add(
        NotNeeded,
        line,
        "links to files only work inside of the directory, and programs are never run",
    );
}

/// Puts them into the order in which Apache uses them.
pub fn sort(sections: &mut [Section]) {
    // Others keep their order.
    sections.sort_by_key(|section| match section.kind {
        Kind::Directory => section.pattern.depth(),
        _ => 0,
    });
}
