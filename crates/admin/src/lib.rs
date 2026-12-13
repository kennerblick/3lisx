//! The management process. It knows no private key of a site and only reaches the
//! server through its control socket.
//!
//! `server` accepts connections, `api` answers requests, `tokens` decides who may
//! ask, `config_file` activates and writes the configuration.

mod api;
mod certificate;
mod config_file;
mod problem;
mod server;
mod tokens;

pub use server::serve;
pub use tokens::{Role, Token, Tokens};
