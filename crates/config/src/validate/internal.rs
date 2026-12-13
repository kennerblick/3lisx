use std::net::SocketAddr;

use super::listeners::overlaps;
use crate::{Config, problem::Report};

/// Checks the addresses that are not meant for visitors.
pub(super) fn check_internal_addresses(report: &mut Report, config: &Config) {
    if let Some(health) = &config.health {
        let what = if health.metrics {
            "the health endpoint with all metrics is"
        } else {
            "the health endpoint is"
        };
        check_address(report, config, "health.address", health.address, what);
    }
    if let Some(admin) = &config.admin {
        let (at, address) = ("admin.address", admin.address);
        check_address(report, config, at, address, "the management is");
        if let Some(health) = &config.health
            && overlaps(address, health.address)
        {
            report.error(at, format!("{address} conflicts with health.address"));
        }
    }
}

fn check_address(report: &mut Report, config: &Config, at: &str, address: SocketAddr, what: &str) {
    if address.port() == 0 {
        report.error(at, "port 0 is not allowed");
    }
    for (i, listener) in config.listeners.iter().enumerate() {
        if overlaps(address, listener.address) {
            let other = listener.address;
            let message = format!("{address} conflicts with listener[{i}] ({other})");
            report.error(at, message);
        }
    }
    if !address.ip().to_canonical().is_loopback() {
        report.warn(at, format!("{what} reachable from other machines"));
    }
}
