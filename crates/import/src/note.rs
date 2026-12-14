use std::{fmt, sync::Arc};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    /// Missing in the active part of the result.
    LeftOut,
    Differs,
    NotNeeded,
}

impl fmt::Display for Level {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::LeftOut => "left out",
            Self::Differs => "differs",
            Self::NotNeeded => "not needed",
        })
    }
}

/// What happened to a setting that was not translated exactly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub level: Level,
    pub file: Arc<str>,
    pub line: usize,
    /// The name of the setting.
    pub setting: String,
    pub message: String,
}

impl fmt::Display for Note {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self {
            level,
            file,
            line,
            setting,
            message,
        } = self;
        let setting = setting.escape_debug();
        write!(f, "{level}: {file}:{line}: {setting}: {message}")
    }
}
