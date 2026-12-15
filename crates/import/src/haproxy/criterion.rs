//! A single condition, as in `acl` or between braces.

use elisx_config::check_path;

use super::{
    Context, Place,
    host::{Kind, Pattern},
    sample::Sample,
};
use crate::{directive::Directive, expression::Rule, route::Path};

#[derive(Debug, Clone)]
pub enum Criterion {
    Host {
        patterns: Vec<Pattern>,
        can_have_port: bool,
    },
    Path {
        paths: Vec<Path>,
        ignores_case: bool,
    },
    Https,
    Port(Vec<u16>),
    Constant(bool),
    /// The import cannot check it.
    Unknown,
}

/// For which requests of a host it is true.
pub enum Truth<'a> {
    Never,
    Always,
    At {
        paths: &'a [Path],
        ignores_case: bool,
    },
    Unknown,
}

/// The words behind the criterion.
#[derive(Default)]
struct Values {
    kind: Option<Kind>,
    ignores_case: bool,
    patterns: Vec<String>,
}

impl Values {
    fn read(context: &mut Context, line: &Directive, words: &[String]) -> Option<Self> {
        let mut values = Self::default();
        let mut words = words.iter().peekable();
        while let Some(flag) = words.next_if(|word| word.starts_with('-')) {
            match flag.as_str() {
                "-i" => values.ignores_case = true,
                "-n" => {}
                "-m" => values.kind = Some(Kind::named(words.next()?)),
                "-f" => {
                    let lines = context.lines(line, words.next()?)?;
                    values.patterns.extend(lines.iter().cloned());
                }
                "--" => break,
                _ => return None,
            }
        }
        values.patterns.extend(words.cloned());
        Some(values)
    }
}

impl Criterion {
    pub fn read(context: &mut Context, line: &Directive, words: &[String]) -> Self {
        Self::known(context, line, words).unwrap_or(Self::Unknown)
    }

    fn known(context: &mut Context, line: &Directive, words: &[String]) -> Option<Self> {
        let (sample, words) = words.split_first()?;
        let mut sample = Sample::read(sample)?;
        let mut kind = Kind::Exact;
        // `hdr_beg` is short for `hdr -m beg`.
        if let Some((name, end)) = sample.source.name.rsplit_once('_')
            && Kind::named(end) != Kind::Other
        {
            kind = Kind::named(end);
            sample.source.name = name.into();
        }
        let values = Values::read(context, line, words)?;
        let kind = values.kind.unwrap_or(kind);
        if sample.is_host() {
            return host(&sample, kind, &values);
        }
        let is_lower = !sample.converters.is_empty();
        if sample.converters.iter().any(|call| call.name != "lower")
            || !sample.source.arguments.is_empty()
        {
            return None;
        }
        let words: Vec<&str> = values.patterns.iter().map(String::as_str).collect();
        match sample.source.name.as_str() {
            // All but the first one also contain the parameters.
            name @ ("path" | "url" | "pathq" | "capture.req.uri")
                if name == "path" || kind == Kind::Begin =>
            {
                let paths = words.iter().map(|text| path(kind, text));
                let paths: Vec<Path> = paths.collect::<Option<_>>()?;
                let has_letters = |path: &Path| path.text().contains(char::is_alphabetic);
                let ignores_case = values.ignores_case || is_lower;
                (!paths.is_empty()).then(|| Self::Path {
                    ignores_case: ignores_case && paths.iter().any(has_letters),
                    paths,
                })
            }
            "ssl_fc" if words.is_empty() => Some(Self::Https),
            "dst_port" => {
                let ports = match words.split_first() {
                    Some((&"eq", ports)) => ports,
                    _ => &words,
                };
                let ports = ports.iter().map(|port| port.parse().ok());
                Some(Self::Port(ports.collect::<Option<_>>()?))
            }
            "always_true" if words.is_empty() => Some(Self::Constant(true)),
            "always_false" if words.is_empty() => Some(Self::Constant(false)),
            _ => None,
        }
    }

    /// Those that every configuration of HAProxy has.
    pub fn predefined(name: &str) -> Self {
        match name {
            "TRUE" | "HTTP" => Self::Constant(true),
            "FALSE" => Self::Constant(false),
            _ => Self::Unknown,
        }
    }

    pub fn truth(&self, place: &Place) -> Truth<'_> {
        let is_true = match self {
            Self::Host {
                patterns,
                can_have_port,
            } => {
                let fits = patterns.iter().map(|p| p.fits(place, *can_have_port));
                let fits: Vec<_> = fits.collect();
                let is_true = fits.contains(&Some(true));
                if !is_true && fits.contains(&None) {
                    return Truth::Unknown;
                }
                is_true
            }
            &Self::Path {
                ref paths,
                ignores_case,
            } => {
                return Truth::At {
                    paths,
                    ignores_case,
                };
            }
            Self::Https => place.is_https(),
            Self::Port(ports) => ports.contains(&place.listener.address.port()),
            Self::Constant(is_true) => *is_true,
            Self::Unknown => return Truth::Unknown,
        };
        match is_true {
            true => Truth::Always,
            false => Truth::Never,
        }
    }

    pub fn hosts(&self) -> Vec<String> {
        match self {
            Self::Host { patterns, .. } => patterns.iter().flat_map(Pattern::hosts).collect(),
            _ => Vec::new(),
        }
    }

    /// Whether it fits hosts that the import cannot name, for example `hdr_beg(host) www.`.
    pub fn has_unnamed_hosts(&self) -> bool {
        match self {
            Self::Host { patterns, .. } => patterns.iter().any(|p| p.hosts().is_empty()),
            _ => false,
        }
    }
}

fn host(sample: &Sample, kind: Kind, values: &Values) -> Option<Criterion> {
    let mut converters = sample.converters.iter();
    let is_known = converters.all(|call| call.name == "lower" || call.removes_port());
    let patterns = values.patterns.iter();
    let patterns = patterns.map(|text| Pattern::new(kind, text, values.ignores_case));
    (is_known && !values.patterns.is_empty()).then(|| Criterion::Host {
        patterns: patterns.collect(),
        can_have_port: sample.can_have_port(),
    })
}

fn path(kind: Kind, text: &str) -> Option<Path> {
    let path = match kind {
        Kind::Exact => Path::Exact(text.into()),
        Kind::Begin => Path::Prefix(text.into()),
        Kind::Expression => Rule::read(text)?.path,
        _ => return None,
    };
    check_path(path.text()).ok()?;
    Some(path)
}
