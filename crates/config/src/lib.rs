//! Configuration model and validation.
//!
//! [`parse`] and [`validate`] are pure: no file system, no network. Everything
//! that looks at the host lives in [`check_files`].

mod files;
mod host_map;
mod model;
mod problem;
mod validate;

pub use files::check_files;
pub use host_map::HostMap;
pub use model::*;
pub use problem::{Problem, Severity};
pub use validate::validate;

/// The configuration schema version this build understands.
pub const SCHEMA_VERSION: u32 = 1;

/// Parses TOML into the model. Unknown keys are errors. The message contains
/// line, column and the offending line.
pub fn parse(text: &str) -> Result<Config, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}
