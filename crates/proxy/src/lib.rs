//! HTTP server and reverse proxy.
//!
//! A request passes through the modules in this order: `server` accepts the
//! connection, `connection` speaks TLS and HTTP, `handler` decides what to
//! do, `routing` finds the site and route, `backend` forwards.

mod activity;
mod backend;
mod connection;
mod handler;
mod headers;
mod limits;
mod listener;
mod log;
mod routing;
mod server;

pub use limits::Limits;
pub use log::event;
pub use server::Server;
