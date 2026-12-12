//! HTTP server and reverse proxy.
//!
//! A request passes through the modules in this order: `endpoint` accepts the
//! connection, `connection` speaks TLS and HTTP, `handler` decides what to
//! do, `routing` finds the site and route, `backend` forwards. `health` answers on
//! its own address. `server` opens the addresses and switches configurations.

mod activity;
mod backend;
mod connection;
mod endpoint;
mod handler;
mod headers;
mod health;
mod limits;
mod listener;
mod log;
mod routing;
mod server;

pub use limits::Limits;
pub use log::event;
pub use server::Server;

/// For the targets in `fuzz/`, which only see public items.
#[cfg(fuzzing)]
pub mod fuzzing {
    pub use crate::{
        headers::prepare_for_backend,
        routing::{RoutePath, requested_authority},
    };
}
