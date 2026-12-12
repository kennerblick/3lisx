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
        assert!(RoutePath::parse(&route.path).is_some(), "{route:?}");
        if let Some(target) = &route.redirect {
            assert!(HeaderValue::from_str(target).is_ok(), "{route:?}");
        }
    }
});
