//! Translates configurations of other web servers. Reads files and changes nothing.
//!
//! Whatever is not translated exactly appears in the notes. Where leaving something out
//! would open what was closed, the whole site is commented out in the result (ADR-0026).
//!
//! `nginx` and `traefik` read and translate. `output` writes the result, `note` explains it,
//! and `route` describes what is possible.

pub mod nginx;
mod note;
mod output;
mod route;
pub mod traefik;

pub use note::{Level, Note};

/// The result of an import.
#[derive(Debug)]
pub struct Import {
    /// A configuration in TOML.
    pub text: String,
    pub notes: Vec<Note>,
    pub active_sites: usize,
    pub inactive_sites: usize,
}
