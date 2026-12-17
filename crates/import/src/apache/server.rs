use super::{
    files::{explain_fallback, explain_index},
    headers,
    known::{UNKNOWN, explain},
    section::{self, Kind, Section, explain_options},
};
use crate::{
    Level::{Differs, LeftOut, NotNeeded},
    directive::Directive,
    note::Notes,
    route::COMPRESSION,
};

/// Settings that get their notes where they are used.
const ELSEWHERE: &str = "accessfilename addhandler addoutputfilter addtype alias aliasmatch \
                         documentroot header limitrequestbody listen mdcertificateauthority \
                         mdomain proxypass proxypassmatch proxypreservehost redirect \
                         redirectmatch redirectpermanent redirecttemp rewriterule scriptalias \
                         scriptaliasmatch serveralias servername sslcertificatechainfile \
                         sslcertificatefile sslcertificatekeyfile sslengine sslverifyclient \
                         wsgiscriptalias wsgiscriptaliasmatch <mdomainset> <virtualhost>";

/// A virtual host with the settings outside of it, which count for it, too.
pub struct Server<'a> {
    pub line: &'a Directive,
    pub main: &'a [Directive],
    pub own: &'a [Directive],
    pub sections: Vec<Section<'a>>,
    /// Settings that concern all requests.
    pub doubts: Vec<String>,
}

impl<'a> Server<'a> {
    pub fn read(notes: &mut Notes, line: &'a Directive, main: &'a [Directive]) -> Self {
        let mut doubts = Vec::new();
        let mut sections = Vec::new();
        for line in main.iter().chain(line.children()) {
            if let Some(kind) = section::kind(line) {
                sections.push(Section::read(notes, line, kind));
            } else if let Err(message) = explain_line(notes, line) {
                doubts.push(notes.doubt(line, message));
            }
        }
        section::sort(&mut sections);
        Self {
            line,
            main,
            own: line.children(),
            sections,
            doubts,
        }
    }

    pub fn lines(&self) -> impl DoubleEndedIterator<Item = &'a Directive> + use<'a> {
        self.main.iter().chain(self.own)
    }

    pub fn all<'n>(
        &self,
        name: &'n str,
    ) -> impl DoubleEndedIterator<Item = &'a Directive> + use<'a, 'n> {
        self.lines().filter(move |line| line.name == name)
    }

    /// The one that counts if every new one replaces those before.
    pub fn last(&self, name: &str) -> Option<&'a Directive> {
        self.all(name).next_back()
    }

    /// Those of the virtual host itself, or the ones outside if it has none.
    pub fn named<'n>(&self, name: &'n str) -> impl Iterator<Item = &'a Directive> + use<'a, 'n> {
        let has_own = self.own.iter().any(|line| line.name == name);
        let lines = if has_own { self.own } else { self.main };
        lines.iter().filter(move |line| line.name == name)
    }

    /// The lines with these names. Those of the virtual host come first.
    pub fn own_first(&self, names: &[&str]) -> Vec<&'a Directive> {
        let lines = self.own.iter().chain(self.main);
        lines.filter(|line| names.contains(&&*line.name)).collect()
    }

    /// The sections that count for a directory.
    pub fn directories(&self, directory: &str) -> impl Iterator<Item = &Section<'a>> {
        let sections = self.sections.iter();
        let sections = sections.filter(|section| section.kind == Kind::Directory);
        sections.filter(move |section| section.pattern.fits_directory(directory))
    }

    /// The sections that could count for files in a directory.
    pub fn files(&self, directory: &str) -> impl Iterator<Item = &Section<'a>> {
        let general = self.sections.iter();
        let general = general.filter(|section| section.kind == Kind::Files);
        let inner = self.directories(directory);
        general.chain(inner.flat_map(|section| &section.files))
    }

    pub fn locations(&self) -> impl DoubleEndedIterator<Item = &Section<'a>> {
        let sections = self.sections.iter();
        sections.filter(|section| section.kind == Kind::Location)
    }
}

/// Settings that count for a whole server.
fn explain_line(notes: &mut Notes, line: &Directive) -> Result<(), &'static str> {
    let value = line.argument(0).to_lowercase();
    match line.name.as_str() {
        name if ELSEWHERE.split_whitespace().any(|known| known == name) => {}
        "directoryindex" => explain_index(notes, line),
        "fallbackresource" => explain_fallback(notes, line),
        "options" => explain_options(notes, line),
        "requestheader" => {
            let message = headers::for_backend(line)?;
            notes.add(Differs, line, message);
        }
        "rewriteoptions" if value.starts_with("inherit") => return Err(UNKNOWN),
        "rewriteoptions" => notes.add(NotNeeded, line, "every rule has its own note"),
        "secruleengine" if value != "on" => {
            notes.add(NotNeeded, line, "ModSecurity refuses nothing");
        }
        "secruleengine" => {
            return Err("3lisx has no firewall for applications such as ModSecurity");
        }
        // Only count together with the one above.
        name if name.starts_with("sec") => {}
        "setoutputfilter" if ["deflate", "brotli_compress"].contains(&&*value) => {
            notes.add(Differs, line, COMPRESSION);
        }
        "usecanonicalname" if value != "off" => {
            let message = "redirects keep the host that the visitor asked for";
            notes.add(Differs, line, message);
        }
        "usecanonicalname" => {}
        "<macro>" => notes.add(NotNeeded, line, "only counts where it is used"),
        "userdir" => {
            let message =
                "directories of users are not supported, so addresses with /~ are missing";
            notes.add(LeftOut, line, message);
        }
        _ => explain(notes, line)?,
    }
    Ok(())
}
