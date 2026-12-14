use hyper::{
    HeaderMap,
    header::{
        CONTENT_SECURITY_POLICY, HeaderName, LOCATION, SERVER, SET_COOKIE,
        STRICT_TRANSPORT_SECURITY, X_CONTENT_TYPE_OPTIONS, X_FRAME_OPTIONS,
    },
    http::response::Parts,
};

use crate::rules::{
    EMBEDDING, FAILING, INSECURE_COOKIE, NO_HSTS, NO_REDIRECT, Rule, TYPE_GUESSING, VERSION_SHOWN,
};

const SOFTWARE: [HeaderName; 3] = [
    SERVER,
    HeaderName::from_static("x-powered-by"),
    HeaderName::from_static("x-aspnet-version"),
];

type Found = (&'static Rule, String);

pub fn judge_encrypted(answer: &Parts) -> Vec<Found> {
    let headers = &answer.headers;
    let mut found = Vec::new();
    if answer.status.is_server_error() {
        found.push((&FAILING, format!("status {}", answer.status)));
    }
    if !headers.contains_key(STRICT_TRANSPORT_SECURITY) {
        found.push(missing(&NO_HSTS, &STRICT_TRANSPORT_SECURITY));
    }
    // A redirect has no content that could be abused.
    if !answer.status.is_redirection() {
        if !has(headers, &X_CONTENT_TYPE_OPTIONS, "nosniff") {
            found.push(missing(&TYPE_GUESSING, &X_CONTENT_TYPE_OPTIONS));
        }
        let policy = has(headers, &CONTENT_SECURITY_POLICY, "frame-ancestors");
        if !policy && !headers.contains_key(X_FRAME_OPTIONS) {
            found.push(missing(&EMBEDDING, &X_FRAME_OPTIONS));
        }
    }
    for name in SOFTWARE {
        let mut values = texts(headers, &name);
        if let Some(value) = values.find(|value| value.contains(|c: char| c.is_ascii_digit())) {
            found.push((&VERSION_SHOWN, format!("{name}: {value}")));
        }
    }
    for cookie in texts(headers, &SET_COOKIE) {
        let mut attributes = cookie.split(';').skip(1);
        if !attributes.any(|attribute| attribute.trim().eq_ignore_ascii_case("secure")) {
            // The value may be a secret.
            let name = cookie.split('=').next().unwrap_or_default();
            found.push((&INSECURE_COOKIE, format!("cookie {name}")));
        }
    }
    found
}

pub fn judge_unencrypted(answer: &Parts) -> Option<Found> {
    let target = texts(&answer.headers, &LOCATION).next().unwrap_or_default();
    let leads_to_https =
        answer.status.is_redirection() && target.to_ascii_lowercase().starts_with("https://");
    let observed = match target {
        "" => format!("status {}", answer.status),
        target => format!("status {}, location: {target}", answer.status),
    };
    (!leads_to_https).then_some((&NO_REDIRECT, observed))
}

fn missing(rule: &'static Rule, name: &HeaderName) -> Found {
    (rule, format!("{name} is missing or has another value"))
}

fn has(headers: &HeaderMap, name: &HeaderName, part: &str) -> bool {
    texts(headers, name).any(|value| value.to_ascii_lowercase().contains(part))
}

fn texts<'a>(headers: &'a HeaderMap, name: &HeaderName) -> impl Iterator<Item = &'a str> {
    let values = headers.get_all(name).iter();
    values.filter_map(|value| value.to_str().ok())
}

#[cfg(test)]
mod tests {
    use hyper::Response;

    use super::*;

    const SECURE: [(&str, &str); 4] = [
        ("strict-transport-security", "max-age=31536000"),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("set-cookie", "id=secret; HttpOnly; Secure"),
    ];

    fn answer(status: u16, headers: &[(&str, &str)]) -> Parts {
        let builder = Response::builder().status(status);
        let add = |builder: hyper::http::response::Builder, (name, value): &(&str, &str)| {
            builder.header(*name, *value)
        };
        let response = headers.iter().fold(builder, add).body(()).unwrap();
        response.into_parts().0
    }

    fn ids(found: &[Found]) -> Vec<&str> {
        found.iter().map(|(rule, _)| rule.id).collect()
    }

    #[test]
    fn encrypted_answers_are_judged() {
        assert_eq!(judge_encrypted(&answer(200, &SECURE)), []);
        for (status, left_out, added, expected) in [
            (502, "", ("a", "b"), "failing"),
            (200, "strict-transport-security", ("a", "b"), "no-hsts"),
            (200, "x-content-type-options", ("a", "b"), "type-guessing"),
            (200, "x-frame-options", ("a", "b"), "embedding"),
            (200, "", ("server", "nginx/1.18.0"), "version-shown"),
            (200, "", ("x-powered-by", "PHP/8.1"), "version-shown"),
            (
                200,
                "",
                ("set-cookie", "id=secret; Path=/secure"),
                "insecure-cookie",
            ),
        ] {
            let kept = SECURE.iter().filter(|(name, _)| *name != left_out);
            let headers: Vec<_> = kept.copied().chain([added]).collect();
            let found = judge_encrypted(&answer(status, &headers));
            assert_eq!(ids(&found), [expected], "{found:?}");
            assert!(!found[0].1.contains("secret"), "{found:?}");
        }
    }

    #[test]
    fn equivalent_headers_are_accepted() {
        let policy = ("content-security-policy", "frame-ancestors 'self'");
        let headers = [SECURE[0], SECURE[1], policy, ("server", "nginx")];
        assert_eq!(judge_encrypted(&answer(200, &headers)), []);
        assert_eq!(judge_encrypted(&answer(307, &SECURE[..1])), []);
    }

    #[test]
    fn unencrypted_answers_must_lead_to_https() {
        let redirect = |target| judge_unencrypted(&answer(301, &[("location", target)]));
        assert_eq!(redirect("https://a.example/"), None);
        assert!(redirect("http://a.example/").is_some());
        assert!(redirect("/login").is_some());
        assert!(judge_unencrypted(&answer(200, &[])).is_some());
    }
}
