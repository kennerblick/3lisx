//! A configuration without errors can be served: its routes are reachable and
//! its redirects can be sent.
#![no_main]

use elisx_config::{Severity, parse, validate};
use elisx_proxy::fuzzing::RoutePath;
use http::HeaderValue;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let Ok(config) = parse(text) else { return };
    if validate(&config)
        .iter()
        .any(|problem| problem.severity == Severity::Error)
    {
        return;
    }
    for route in config.sites.iter().flat_map(|site| &site.routes) {
        let path = RoutePath::parse(&route.path);
        let is_reachable = |path: RoutePath| route.upstream.is_none() || path.is_unambiguous();
        assert!(path.is_some_and(is_reachable), "{route:?}");
        if let Some(target) = &route.redirect {
            assert!(HeaderValue::from_str(target).is_ok(), "{route:?}");
        }
    }
});
