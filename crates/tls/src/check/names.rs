use x509_parser::{certificate::X509Certificate, extensions::GeneralName};

use super::{Finding, error};

pub(super) fn check_names(leaf: &X509Certificate, hosts: &[String]) -> Vec<Finding> {
    // The common name is ignored, as in browsers.
    let names: Vec<&str> = match leaf.subject_alternative_name() {
        Ok(Some(extension)) => extension
            .value
            .general_names
            .iter()
            .filter_map(|name| match name {
                GeneralName::DNSName(name) => Some(*name),
                _ => None,
            })
            .collect(),
        Ok(None) => Vec::new(),
        Err(e) => return vec![error(format!("invalid subject alternative name: {e}"))],
    };
    hosts
        .iter()
        .filter(|host| !names.iter().any(|name| covers(name, host)))
        .map(|host| {
            error(format!(
                "does not cover host {host:?}, only {}",
                if names.is_empty() {
                    "no host names at all".into()
                } else {
                    names.join(", ")
                }
            ))
        })
        .collect()
}

/// A wildcard stands for exactly one label. A wildcard host therefore needs the
/// same wildcard in the certificate.
fn covers(name: &str, host: &str) -> bool {
    if name.eq_ignore_ascii_case(host) {
        return true;
    }
    match (name.strip_prefix("*."), host.split_once('.')) {
        (Some(suffix), Some((label, parent))) => {
            label != "*" && suffix.eq_ignore_ascii_case(parent)
        }
        _ => false,
    }
}
