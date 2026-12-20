//! Asks another web server, imports its configuration, and asks 3lisx the same.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod apache;
mod caddy;
#[allow(dead_code)]
#[path = "../../../cli/tests/run/common.rs"]
mod common;
mod haproxy;
mod nginx;
mod php;
mod traefik;
mod whole_site;

use std::path::{Path, PathBuf};

/// Built next to 3lisx-migrate, but Cargo names only executables of the same package.
fn program() -> PathBuf {
    let program = Path::new(env!("CARGO_BIN_EXE_3lisx-migrate")).with_file_name("3lisx");
    assert!(program.exists(), "run `cargo build --workspace` first");
    program
}
