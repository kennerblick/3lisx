use x509_parser::{certificate::X509Certificate, extensions::GeneralName};

use super::{Finding, error};

/// All names in the certificate. The common name is ignored, as in browsers.
fn names_of<'a>(leaf: &'a X509Certificate) -> Result<Vec<&'a GeneralName<'a>>, Finding> {
    match leaf.subject_alternative_name() {
        Ok(Some(extension)) => Ok(extension.value.general_names.iter().collect()),
        Ok(None) => Ok(Vec::new()),
        Err(e) => Err(error(format!("invalid subject alternative name: {e}"))),
    }
}

pub(super) fn check_names(leaf: &X509Certificate, hosts: &[String]) -> Vec<Finding> {
    let names: Vec<&str> = match names_of(leaf) {
        Ok(names) => names
            .into_iter()
            .filter_map(|name| match name {
                GeneralName::DNSName(name) => Some(*name),
                _ => None,
            })
            .collect(),
        Err(finding) => return vec![finding],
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

/// Names that were not ordered: an authority that adds some could serve others with this key.
pub(super) fn extra_names(leaf: &X509Certificate, hosts: &[String]) -> Vec<Finding> {
    let Ok(names) = names_of(leaf) else {
        return Vec::new();
    };
    let is_ordered = |name: &GeneralName| match name {
        GeneralName::DNSName(name) => hosts.iter().any(|host| host.eq_ignore_ascii_case(name)),
        _ => false,
    };
    let extra = names.into_iter().filter(|name| !is_ordered(name));
    let text = |name: &GeneralName| match name {
        GeneralName::DNSName(name) => (*name).to_owned(),
        other => other.to_string(),
    };
    extra
        .map(|name| error(format!("also names {}, which was not ordered", text(name))))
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
