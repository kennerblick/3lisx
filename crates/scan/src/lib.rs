//! Looks for weaknesses of a site (ADR-0024).
//!
//! `configuration` judges its settings. `outside` asks for its start page like a
//! visitor, and `answer` judges what comes back. All that can be found is in `rules`.

mod answer;
mod configuration;
mod outside;
mod rules;

use elisx_config::{Config, Site};
use serde::Serialize;

use rules::Rule;

/// Host names that are asked for at most, so that the check has an end.
const MOST_HOSTS: usize = 20;

#[derive(Debug, Serialize)]
pub struct Report {
    /// Host names that were asked for.
    pub checked: Vec<String>,
    /// Wildcards, and everything after the first names.
    pub skipped: Vec<String>,
    /// The important ones come first.
    pub findings: Vec<Finding>,
}

#[derive(Debug, Serialize)]
pub struct Finding {
    #[serde(flatten)]
    rule: &'static Rule,
    /// `None` if it does not depend on the host name.
    #[serde(skip_serializing_if = "Option::is_none")]
    host: Option<String>,
    observed: String,
}

/// Expects a site of this configuration, which must have passed all checks.
pub async fn check(config: &Config, site: &Site) -> Result<Report, String> {
    let (checked, skipped) = choose(&site.hosts);
    let mut findings = configuration::check(config, site);
    findings.extend(outside::check(config, site, &checked).await?);
    findings.sort_by_key(|finding| finding.rule.severity);
    Ok(Report {
        checked,
        skipped,
        findings,
    })
}

/// Which hosts to ask for and which to leave out.
fn choose(hosts: &[String]) -> (Vec<String>, Vec<String>) {
    let (mut checked, mut skipped): (Vec<_>, Vec<_>) = hosts
        .iter()
        .cloned()
        .partition(|host| !host.starts_with('*'));
    if checked.len() > MOST_HOSTS {
        skipped.extend(checked.split_off(MOST_HOSTS));
    }
    (checked, skipped)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_and_too_many_hosts_are_left_out() {
        let mut hosts = vec!["*.example".to_owned()];
        hosts.extend((0..=MOST_HOSTS).map(|i| format!("{i}.example")));
        let (checked, skipped) = choose(&hosts);
        assert_eq!(checked, hosts[1..=MOST_HOSTS]);
        assert_eq!(skipped, ["*.example", "20.example"]);
    }
}
