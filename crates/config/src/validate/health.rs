use super::listeners::overlaps;
use crate::{Health, Listener, problem::Report};

const AT: &str = "health.address";

pub(super) fn check_health(report: &mut Report, health: &Health, listeners: &[Listener]) {
    let address = health.address;
    if address.port() == 0 {
        report.error(AT, "port 0 is not allowed");
    }
    for (i, listener) in listeners.iter().enumerate() {
        if overlaps(address, listener.address) {
            report.error(
                AT,
                format!(
                    "{address} conflicts with listener[{i}] ({})",
                    listener.address
                ),
            );
        }
    }
    if !address.ip().to_canonical().is_loopback() {
        report.warn(AT, "the health endpoint is reachable from other machines");
    }
}
