//! HTTP server and reverse proxy.
//!
//! A request passes through the modules in this order: `endpoint` accepts the connection if
//! `gate` allows it, `connection` speaks TLS and HTTP, `handler` finds the site with
//! `routing` and limits the requests of a client with `clients` (at a time) and `throttle`
//! (per second). `login` asks whether the request may pass. Then `files` reads from disk, or
//! `forward` asks `cache` and `backend` and prepares both directions with `headers` and
//! `compression`. `scripts` finds the file that a FastCGI backend may run. `blocking` keeps
//! work with the disk away from everything else, and `processing` leaves processors free while
//! others compute. `upload` and `delivery` carry the bodies,
//! and `pace` measures whether the client is too slow.
//!
//! `answer` holds what every answer needs, also refusals. `websocket` takes over a
//! connection after its switch. `health` answers on its own address. `server` opens the
//! addresses and switches configurations.

mod activity;
mod answer;
mod backend;
mod blocking;
mod cache;
mod cache_control;
mod challenges;
mod clients;
mod compression;
mod connection;
mod delivery;
mod endpoint;
mod files;
mod forward;
mod gate;
mod handler;
mod headers;
mod health;
mod limits;
mod listener;
mod log;
mod login;
mod lru;
mod metrics;
mod pace;
mod processing;
mod routing;
mod scripts;
mod server;
mod throttle;
mod upload;
mod websocket;

pub use challenges::{Challenges, PublishedAnswer};
pub use clients::{Clients, client};
pub use limits::Limits;
pub use log::{event, flush, with_causes};
pub use metrics::CertificateInUse;
pub use server::Server;

/// For the targets in `fuzz/`, which only see public items.
#[cfg(fuzzing)]
pub mod fuzzing {
    pub use crate::{
        backend::read_fuzzed as read_fastcgi_answer,
        headers::prepare_for_backend,
        log::redact::redact,
        routing::{RoutePath, requested_authority},
    };
}
