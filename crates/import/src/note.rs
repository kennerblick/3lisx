use std::{collections::HashSet, fmt, sync::Arc};

pub const KEY_EXCHANGE: &str = "tls_profile decides about the key exchange: \"hybrid-p384\" does not \
                                accept X25519 alone, the default \"modern\" does";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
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
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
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

/// A setting in a file that notes can refer to.
pub trait Place {
    fn file(&self) -> &Arc<str>;
    fn line(&self) -> usize;
    fn setting(&self) -> &str;
}

#[derive(Default)]
pub struct Notes(Vec<Note>);

impl Notes {
    pub fn add(&mut self, level: Level, place: &impl Place, message: impl Into<String>) {
        self.0.push(Note {
            level,
            file: place.file().clone(),
            line: place.line(),
            setting: place.setting().into(),
            message: message.into(),
        });
    }

    /// For settings that often appear many times in a row. One note is enough for them.
    pub fn add_for_all(&mut self, level: Level, place: &impl Place, message: &str) {
        let is_repeated = self.0.last().is_some_and(|last| {
            last.setting == place.setting() && last.file == *place.file() && last.message == message
        });
        if !is_repeated {
            self.add(level, place, message);
        }
    }

    /// Returns the reason for the result, where the site is commented out because of it.
    pub fn doubt(&mut self, place: &impl Place, message: &str) -> String {
        self.add(Level::LeftOut, place, message);
        let (file, line, setting) = (place.file(), place.line(), place.setting());
        format!("{file}:{line}: {setting}: {message}")
    }

    pub fn count(&self) -> usize {
        self.0.len()
    }

    /// For something that 3lisx does anyway.
    pub fn forget_since(&mut self, first: usize) {
        self.0.truncate(first);
    }

    /// For something that turned out to be left out. Other differences in it do not matter
    /// any more. `first` is the count before it was translated.
    pub fn only_left_out_since(&mut self, first: usize) {
        let mut own = self.0.split_off(first);
        own.retain(|note| note.level == Level::LeftOut);
        self.0.extend(own);
    }

    /// The most important ones first, and each only once.
    pub fn sorted(mut self) -> Vec<Note> {
        let mut seen = HashSet::new();
        self.0.retain(|note| seen.insert(note.clone()));
        self.0.sort_by_key(|note| note.level);
        self.0
    }
}
