use std::net::SocketAddr;

use crate::{Listener, Protocol, TlsProfile, problem::Report};

pub(super) fn check_listeners(report: &mut Report, listeners: &[Listener]) {
    if listeners.is_empty() {
        report.error("listener", "at least one listener is required");
    }
    for (i, listener) in listeners.iter().enumerate() {
        if listener.address.port() == 0 {
            report.error(format!("listener[{i}].address"), "port 0 is not allowed");
        }
        for (j, other) in listeners[..i].iter().enumerate() {
            if overlaps(listener.address, other.address) {
                report.error(
                    format!("listener[{i}].address"),
                    format!(
                        "{} conflicts with listener[{j}] ({})",
                        listener.address, other.address
                    ),
                );
            }
        }
        let at = format!("listener[{i}].tls_profile");
        match (listener.protocol, listener.tls_profile) {
            (Protocol::Http, Some(_)) => {
                report.error(at, "only valid for protocol \"https\"");
            }
            (Protocol::Https, Some(TlsProfile::Compatibility)) => report.warn(
                at,
                "\"compatibility\" enables TLS 1.2, whose key exchange is never post-quantum safe",
            ),
            (Protocol::Https, Some(TlsProfile::Strict)) => report.warn(
                at,
                "\"strict\" locks out all clients without hybrid post-quantum key exchange",
            ),
            (Protocol::Https, Some(TlsProfile::HybridP384)) => report.warn(
                at,
                "\"hybrid-p384\" locks out clients with neither hybrid key exchange nor P-384",
            ),
            _ => {}
        }
    }
}

/// Same port and same or wildcard address. IPv6 sockets are to be bound
/// v6-only (docs/ARCHITECTURE.md), so `[::]` and `0.0.0.0` do not collide.
pub(super) fn overlaps(a: SocketAddr, b: SocketAddr) -> bool {
    // `::ffff:a.b.c.d` is the IPv4 address it wraps.
    let (x, y) = (a.ip().to_canonical(), b.ip().to_canonical());
    a.port() == b.port()
        && x.is_ipv4() == y.is_ipv4()
        && (x == y || x.is_unspecified() || y.is_unspecified())
}
