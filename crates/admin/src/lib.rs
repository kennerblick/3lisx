//! The management process. It knows no private key of a site and only reaches the
//! server through its control socket.
//!
//! `server` accepts connections, `caller` finds out who asks, `api` answers,
//! `gui` delivers the pages, `openapi` describes the answers, `config_file` activates and writes the configuration, `core` talks to the server.
//! `rollback` is for the command line, `edit` changes single sites, `login` checks passwords.
//! `database` contains `users`, `sessions`, `tokens` and the `audit` log, `secret` creates keys.

mod api;
mod audit;
mod caller;
mod certificate;
mod config_file;
mod core;
mod database;
mod edit;
mod gui;
mod login;
mod openapi;
mod problem;
mod rollback;
mod secret;
mod server;
mod sessions;
mod tokens;
mod users;

pub use database::Database;
pub use problem::Problem;
pub use rollback::roll_back;
pub use server::serve;
pub use tokens::{Account, Role, Token};
