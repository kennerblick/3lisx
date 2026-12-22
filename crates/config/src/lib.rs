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
mod parse;
mod problem;
mod protection;
mod routing;
mod validate;
mod write;

pub use acme::Acme;
pub use files::{
    check_directory, check_files, check_private, open_regular, read_file, read_private,
};
pub use host_map::HostMap;
pub use log::{Log, LogFormat};
pub use model::*;
pub use parse::parse;
pub use problem::{Problem, Severity};
pub use protection::lost_protection;
use routing::MOST_COMPARISONS;
pub use routing::{Scope, find_route, folded, is_program};
pub use validate::{
    check_host, check_login_header, check_login_page, check_path, check_server, check_start_page,
    plain_name, validate,
};
pub use write::{create_file, new_file, rename_file, replace_file, write_file};

/// The configuration schema version this build understands.
pub const SCHEMA_VERSION: u32 = 1;
