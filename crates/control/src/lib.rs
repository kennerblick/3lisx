//! Client of the control socket. The server side belongs to the process that is
//! controlled, the protocol is described in docs/ARCHITECTURE.md.

use std::{
    env,
    path::{Path, PathBuf},
};

#[cfg(unix)]
mod client;
#[cfg(unix)]
pub use client::ask;

/// Headers of an activation: who wants it and why.
pub const USER: &str = "3lisx-user";
pub const COMMENT: &str = "3lisx-comment";

/// Appears in the history in place of the name of a user or token.
pub const COMMAND_LINE: &str = "command-line";

const DEFAULT_RUNTIME: &str = "/run/3lisx";

/// systemd names the directory of a service in `RUNTIME_DIRECTORY`.
pub fn socket_path() -> PathBuf {
    let directory = env::var_os("RUNTIME_DIRECTORY").unwrap_or_else(|| DEFAULT_RUNTIME.into());
    Path::new(&directory).join("control.sock")
}

/// Only for development: other systems have no control socket.
#[cfg(not(unix))]
pub async fn ask(_: hyper::Request<String>) -> Result<hyper::Response<String>, String> {
    Err("this system has no control socket".into())
}
