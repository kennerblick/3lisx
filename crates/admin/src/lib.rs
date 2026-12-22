//! The management process. It knows no private key of a site and only reaches the
//! server through its control socket.
//!
//! `server` accepts connections, `caller` finds out who asks, `api` answers,
//! `gui` delivers the pages, `openapi` describes the answers, `config_file` activates and writes the configuration, `core` talks to the server.
//! `rollback` is for the command line, `edit` changes single parts, `login` checks passwords,
//! `checks` limits how often configurations are checked.
//! `attempts` counts the failed ones, `audit` decides what gets into the audit log.
//! `database` contains `users`, `second_factor`, `sessions`, `tokens` and the log's `entries`,
//! `secret` creates keys, `one_time_code` calculates codes of authenticator apps.

mod api;
mod attempts;
mod audit;
mod caller;
mod certificate;
mod checks;
mod config_file;
mod cooldowns;
mod core;
mod database;
mod edit;
mod entries;
mod gui;
mod login;
mod one_time_code;
mod openapi;
mod problem;
mod rollback;
mod second_factor;
mod secret;
mod server;
mod sessions;
mod tokens;
mod users;

pub use database::Database;
pub use problem::Problem;
pub use rollback::roll_back;
pub use server::serve;

/// For the targets in `fuzz/`, which only see public items.
#[cfg(fuzzing)]
pub mod fuzzing {
    pub use crate::api::edit_fuzzed;
}
pub use tokens::{Account, RECOMMENDED_DAYS, Role, Token};
