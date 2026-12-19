use elisx_config::{Config, Listener, Protocol, Route, Site, TlsProfile};

use crate::{
    Finding,
    rules::{NO_REQUEST_LIMIT, OLD_CLIENTS, Rule, UNENCRYPTED},
};

pub fn check(config: &Config, site: &Site) -> Vec<Finding> {
    let mut findings = Vec::new();
    let mut add = |rule: &'static Rule, observed: String| {
        findings.push(Finding {
            rule,
            host: None,
            observed,
        });
    };
    for listener in listeners_of(config, site) {
        let name = &listener.name;
        let paths: Vec<String> = unencrypted(site).map(Route::title).collect();
        if listener.protocol == Protocol::Http && !paths.is_empty() {
            add(
                &UNENCRYPTED,
                format!("listener {name}, paths {}", paths.join(" ")),
            );
        }
        if listener.tls_profile == Some(TlsProfile::Compatibility) {
            add(&OLD_CLIENTS, format!("listener {name}"));
        }
    }
    let is_unlimited = |route: &Route| route.upstream.is_some() && route.limit.is_none();
    if site.limit.is_none() && site.routes.iter().any(is_unlimited) {
        add(&NO_REQUEST_LIMIT, "no entry \"limit\"".into());
    }
    findings
}

pub fn listeners_of<'a>(config: &'a Config, site: &'a Site) -> impl Iterator<Item = &'a Listener> {
    let mut listeners = config.listeners.iter();
    std::iter::from_fn(move || listeners.find(|listener| site.listeners.contains(&listener.name)))
}

/// Routes that answer over HTTP with something else than a redirect to HTTPS.
pub fn unencrypted(site: &Site) -> impl Iterator<Item = &Route> {
    site.routes.iter().filter(|route| {
        let target = route.redirect.as_deref().unwrap_or_default();
        !target.to_ascii_lowercase().starts_with("https://")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SECURE: &str = r#"
        version = 1
        [[listener]]
        name = "http"
        address = "0.0.0.0:80"
        protocol = "http"
        [[listener]]
        name = "https"
        address = "0.0.0.0:443"
        protocol = "https"
        [[upstream]]
        name = "app"
        servers = ["http://localhost:1"]
        [[site]]
        hosts = ["a.example"]
        listeners = ["https"]
        limit = { requests_per_second = 1, burst = 1 }
        [[site.route]]
        path = "/"
        upstream = "app"
        [[site]]
        hosts = ["a.example"]
        listeners = ["http"]
        [[site.route]]
        path = "/"
        redirect = "https://{host}{uri}"
    "#;

    fn found(text: &str) -> Vec<(&'static str, String)> {
        let config = elisx_config::parse(text).unwrap();
        let findings = config.sites.iter().flat_map(|site| check(&config, site));
        findings.map(|f| (f.rule.id, f.observed)).collect()
    }

    #[test]
    fn settings_are_judged() {
        assert_eq!(found(SECURE), []);
        let limit = "limit = { requests_per_second = 1, burst = 1 }";
        let for_route = SECURE.replace(limit, "").replace(
            "upstream = \"app\"",
            &format!("upstream = \"app\"\n{limit}"),
        );
        assert_eq!(found(&for_route), []);
        for (from, to, id, observed) in [
            (
                r#"redirect = "https://{host}{uri}""#,
                r#"root = "/srv""#,
                "unencrypted",
                "listener http, paths /",
            ),
            (
                r#""https://{host}{uri}""#,
                r#""http://b.example""#,
                "unencrypted",
                "listener http, paths /",
            ),
            (
                r#"protocol = "https""#,
                "protocol = \"https\"\ntls_profile = \"compatibility\"",
                "old-clients",
                "listener https",
            ),
            (
                "limit = { requests_per_second = 1, burst = 1 }",
                "",
                "no-request-limit",
                "no entry \"limit\"",
            ),
        ] {
            assert!(SECURE.contains(from));
            assert_eq!(found(&SECURE.replace(from, to)), [(id, observed.into())]);
        }
    }
}
