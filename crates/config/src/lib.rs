//! Configuration model and validation.
//!
//! [`parse`] and [`validate`] are pure: no file system, no network. Everything
//! that looks at the host lives in [`check_files`], and
//! [`replace_file`] is how all parts of 3lisx write their files.

mod acme;
mod files;
mod host_map;
mod log;
mod model;
mod problem;
mod protection;
mod routing;
mod validate;
mod write;

pub use acme::Acme;
pub use files::{check_files, is_private};
pub use host_map::HostMap;
pub use log::{Log, LogFormat};
pub use model::*;
pub use problem::{Problem, Severity};
pub use protection::lost_protection;
use routing::MOST_COMPARISONS;
pub use routing::{Scope, find_route, is_program};
pub use validate::{
    check_host, check_login_page, check_path, check_server, check_start_page, validate,
};
pub use write::{new_file, rename_file, replace_file, write_file};

/// The configuration schema version this build understands.
pub const SCHEMA_VERSION: u32 = 1;

/// Parses TOML into the model. Unknown keys are errors. The message contains
/// line, column and the offending line.
pub fn parse(text: &str) -> Result<Config, String> {
    toml::from_str(text).map_err(|e| e.to_string())
}
