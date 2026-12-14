//! Translates configurations of other web servers. Reads files and changes nothing.
//!
//! Whatever is not translated exactly appears in the notes. Where leaving something out
//! would open what was closed, the whole site is commented out in the result (ADR-0026).
//!
//! `nginx` reads and translates, `output` writes the result, `note` explains it.

pub mod nginx;
mod note;
mod output;

pub use note::{Level, Note};

/// The result of an import.
pub struct Import {
    /// A configuration in TOML.
    pub text: String,
    pub notes: Vec<Note>,
    pub active_sites: usize,
    pub inactive_sites: usize,
}
