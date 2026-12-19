//! Translates configurations of other web servers. Reads files and changes nothing.
//!
//! Whatever is not translated exactly appears in the notes. Where leaving something out
//! would open what was closed, the whole site is commented out in the result (ADR-0026).
//!
//! `apache`, `caddy`, `haproxy`, `nginx` and `traefik` read and translate. `arrange` decides
//! which routes a host can get, `group` turns hosts into sites, `output` writes the result,
//! and `note` explains it. `disk` reads files, within the `budget`.

pub mod apache;
mod arrange;
mod budget;
pub mod caddy;
mod certificate;
mod directive;
mod disk;
mod expression;
mod files;
mod group;
pub mod haproxy;
pub mod nginx;
mod note;
mod output;
mod route;
pub mod traefik;
mod units;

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
